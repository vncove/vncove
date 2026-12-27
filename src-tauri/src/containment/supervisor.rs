//! The process that stands between VNCove and a contained game.
//!
//! VNCove starts a second copy of itself with [`FLAG`] and sends it the job on one line. The
//! supervisor prepares the game, checks its sandbox while the game is still held before its first
//! instruction, and answers that it is ready. Only when VNCove replies [`GO_ON`] does the game
//! run, so a launch that VNCove gave up on never starts one. The supervisor then says whether the
//! system started it, stays until the game exits, and stops anything it left behind, even if
//! VNCove has been closed meanwhile.
//!
//! A supervisor that gets stuck before that reply ends itself after the time in its second
//! argument. The game ends with it: it is still held, and waits for a word that can't come.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::Job;
use crate::title_lock;
use crate::tool::tool;

const FLAG: &str = "--vncove-contain";
/// Long enough for a busy computer; the rules normally apply within milliseconds.
const START_LIMIT: Duration = Duration::from_secs(30);
/// How long a failed launch may take to clean up before VNCove reports it.
const STOP_LIMIT: Duration = Duration::from_secs(5);
/// By then VNCove has reported the launch as failed.
const GIVE_UP: Duration = START_LIMIT.saturating_add(STOP_LIMIT);
const GO_ON: &str = "ok";

#[derive(Serialize, Deserialize)]
enum Reply {
    /// The game is held, with its rules in force. This is its process ID.
    Ready(u32),
    Running,
    Failed(String),
}

/// Ends this process unless [`Deadline::is_met`] is called in time.
struct Deadline(Arc<AtomicBool>);

impl Deadline {
    fn new(limit: Duration) -> Self {
        let settled = Arc::new(AtomicBool::new(false));
        let late = settled.clone();
        std::thread::spawn(move || {
            std::thread::sleep(limit);
            if !late.swap(true, Ordering::SeqCst) {
                std::process::exit(1);
            }
        });
        Self(settled)
    }

    fn is_met(&self) -> bool {
        !self.0.swap(true, Ordering::SeqCst)
    }
}

/// Act as the supervisor if this process was started as one. Call first thing in `main`.
pub fn run_if_requested() -> bool {
    if std::env::args_os().nth(1).is_none_or(|arg| arg != FLAG) {
        return false;
    }
    #[cfg(unix)]
    close_inherited_files();
    let limit = std::env::args().nth(2).and_then(|ms| ms.parse().ok()).map_or(GIVE_UP, Duration::from_millis);
    let deadline = Deadline::new(limit);
    let mut line = String::new();
    let mut input = std::io::stdin().lock();
    let job = input
        .read_line(&mut line)
        .map_err(|e| e.to_string())
        .and_then(|_| serde_json::from_str::<Job>(&line).map_err(|e| e.to_string()));
    let result = job.and_then(|job| {
        let may_start = |pid| {
            let mut answer = String::new();
            // Nothing to read means that VNCove gave up on this launch or quit.
            reply(&Reply::Ready(pid))
                && input.read_line(&mut answer).is_ok()
                && answer.trim_end() == GO_ON
                && deadline.is_met()
        };
        // Counts as open until the last of the game is gone.
        let (data, id) = title_lock::of_sandbox(&job.policy.root).ok_or("Its sandbox isn’t in VNCove’s data.")?;
        let _open = title_lock::mark_open(&data, id)?;
        run(&job, may_start, || _ = reply(&Reply::Running))
    });
    if let Err(why) = result {
        reply(&Reply::Failed(why));
    }
    true
}

/// False when nobody is listening any more.
fn reply(reply: &Reply) -> bool {
    let Ok(mut line) = serde_json::to_vec(reply) else { return false };
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    out.write_all(&line).and_then(|()| out.flush()).is_ok()
}

/// A file VNCove or one of its libraries left open would otherwise pass to the game, and an
/// open file works whatever the rules say about its path.
#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "lists this process’s own open files")]
fn close_inherited_files() {
    let open: Vec<i32> = std::fs::read_dir("/dev/fd")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse().ok())
        .filter(|&fd| fd > 2)
        .collect();
    for fd in open {
        unsafe { libc::close(fd) };
    }
}

/// Prepare the job, and ask `may_start` once its rules are known to be in force. If the answer is
/// no, nothing of the game ever runs. Otherwise start it, call `running`, and return when it is over.
fn run(job: &Job, may_start: impl FnOnce(u32) -> bool, running: impl FnOnce()) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return super::macos::run(job, may_start, running);
    #[cfg(target_os = "linux")]
    return super::linux::run(job, may_start, running);
    #[cfg(windows)]
    return super::windows::run(job, may_start, running);
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        let _ = (job, may_start, running);
        Err("VNCove has no sandbox for this system.".into())
    }
}

/// Return once whatever the game left running should be stopped. A game that restarts itself, as
/// Ren'Py does after some settings change, is left alone for as long as it has a window.
#[cfg(any(target_os = "macos", windows))]
pub(super) fn outlast(left: impl Fn() -> Vec<u32>) {
    /// How long a game may take to come back.
    const RESTART_LIMIT: Duration = Duration::from_secs(10);
    let mut last_seen = std::time::Instant::now();
    loop {
        let left = left();
        if left.is_empty() {
            return;
        }
        if left.into_iter().any(crate::cores::host::pid_has_window) {
            last_seen = std::time::Instant::now();
        } else if last_seen.elapsed() > RESTART_LIMIT {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// Hand a checked job to a new supervisor and wait for its answer.
pub(super) fn start(job: &Job) -> Result<u32, String> {
    let failed = |why: String| {
        format!("The sandbox couldn’t start, so this title wasn’t opened. {why}")
    };
    let exe = std::env::current_exe().map_err(|e| failed(e.to_string()))?;
    let mut cmd = tool(exe);
    cmd.arg(FLAG).arg(GIVE_UP.as_millis().to_string()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|e| failed(e.to_string()))?;
    let mut stdin = child.stdin.take();
    let mut send = |line: &[u8]| {
        let to = stdin.as_mut().ok_or("no input")?;
        to.write_all(line).and_then(|()| to.write_all(b"\n")).and_then(|()| to.flush()).map_err(|e| e.to_string())
    };
    let sent = serde_json::to_vec(job).map_err(|e| e.to_string()).and_then(|job| send(&job));
    let stdout = child.stdout.take();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let lines = stdout.into_iter().flat_map(|out| BufReader::new(out).lines()).map_while(Result::ok);
        // The second is the last one, so this doesn't wait for the game to end.
        let _ = lines.take(2).try_for_each(|line| tx.send(line));
    });
    // `None` when it takes too long.
    let hear = || match rx.recv_timeout(START_LIMIT) {
        Err(mpsc::RecvTimeoutError::Timeout) => Ok(None),
        line => line.ok().and_then(|l| serde_json::from_str(&l).ok()).map(Some).ok_or("It stopped without a reason."),
    };
    let answer = sent.and_then(|()| match hear()? {
        Some(Reply::Ready(pid)) => {
            send(GO_ON.as_bytes())?;
            match hear()? {
                Some(Reply::Failed(why)) => Err(why),
                // Without an answer the game may be running by now, so it isn't reported as failed.
                _ => Ok(pid),
            }
        }
        Some(Reply::Failed(why)) => Err(why),
        Some(Reply::Running) => Err("It gave a wrong answer.".into()),
        None => Err("It took too long.".into()),
    });
    drop(stdin);
    if answer.is_err() {
        // Normally over at once. One that is stuck ends itself; see `Deadline`.
        let start = std::time::Instant::now();
        while start.elapsed() < STOP_LIMIT && matches!(child.try_wait(), Ok(None)) {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    collect(child);
    answer.map_err(failed)
}

/// Wait for the supervisor to finish, so it doesn't linger as a zombie.
fn collect(mut child: Child) {
    std::thread::spawn(move || child.wait());
}
