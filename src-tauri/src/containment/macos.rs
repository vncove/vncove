//! macOS: a deny-by-default Seatbelt profile, plus a sweep for processes the game leaves behind.
//!
//! The profile applies to the game and everything it starts, and can't be removed from inside.
//! Seatbelt's functions are not a documented API, but they are what `sandbox-exec`, browsers and
//! App Sandbox itself use, and there is no supported way to confine someone else's program.

use std::ffi::{c_char, c_int, CStr, CString};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::{supervisor, Job};

/// `system.sb` is Apple's shared base: system libraries, logging and similar read-only basics.
/// Everything a game needs beyond it is listed here by name, and anything else is refused.
///
/// Left out: Apple events, the clipboard, the camera, the microphone, screen capture, Bluetooth,
/// printing, the keychain services and TCC. Leaving `lsopen` out doesn't stop a game from opening
/// a web page or another installed app. See docs/THREAT_MODEL.md. A program the game wrote itself
/// runs only inside this sandbox.
const PROFILE: &str = r#"(version 1)
(deny default)
(import "system.sb")
(system-graphics)

; Framework helpers. system.sb allows every one of them, so start again from none.
(deny mach-lookup (xpc-service-name-prefix ""))
(allow mach-lookup
    (xpc-service-name "com.apple.MTLCompilerService")
    (xpc-service-name "com.apple.audio.SandboxHelper")
    ; AppKit retries these in a tight loop when they are refused.
    (xpc-service-name "com.apple.SafariPlatformSupport.Helper")
    (xpc-service-name "com.apple.TextInputUI.xpc.CursorUIViewService")
    (xpc-service-name "com.apple.ViewBridgeAuxiliary")
    (xpc-service-name "com.apple.hiservices-xpcservice"))

; Windows, fonts, keyboard layouts and sound output.
(allow mach-lookup
    (global-name "com.apple.CoreServices.coreservicesd")
    (global-name "com.apple.FontObjectsServer")
    (global-name "com.apple.audio.AudioComponentRegistrar")
    (global-name "com.apple.audio.audiohald")
    (global-name "com.apple.audio.coreaudiod")
    (global-name "com.apple.audioanalyticsd")
    (global-name "com.apple.coreservices.launchservicesd")
    (global-name "com.apple.dock.fullscreen")
    (global-name "com.apple.dock.server")
    (global-name "com.apple.fonts")
    (global-name "com.apple.touchbarserver.mig")
    (global-name "com.apple.tsm.uiserver")
    (global-name "com.apple.window_proxies")
    (global-name "com.apple.windowmanager.server")
    (global-name "com.apple.windowserver.active")
    (global-name (param "MARK"))
    ; Nothing has this name. Being allowed to look for it tells VNCove's own program where it is.
    (global-name "com.vncove.contained"))
(allow user-preference-read (preference-domain
    "kCFPreferencesAnyApplication"
    "com.apple.Accessibility"
    "com.apple.HIToolbox"
    "com.apple.gms.availability"
    "com.apple.universalaccess"))
(allow file-read*
    (subpath "/Library/Audio/Plug-Ins/HAL")
    (subpath "/Library/Fonts")
    (literal "/private/var/db/.AppleSetupDone")
    (literal "/private/var/select/sh"))
; What runs games built only for Intel Macs. From macOS 15 they work without this.
(allow file-read-data (literal "/Library/Apple/usr/libexec/oah/libRosettaRuntime"))

; Its own processes, and nobody else's.
(allow process-fork)
(deny process-info*)
(allow process-info* (target self))
(allow process-info-pidinfo (target same-sandbox))
(allow signal (target same-sandbox))

; Launch scripts use the ordinary command line tools. They run under these same rules.
(allow process-exec file-read* (subpath "/bin") (subpath "/usr/bin"))

(allow file-read-metadata
    (path-ancestors (param "GAME"))
    (path-ancestors (param "ROOT"))
    (path-ancestors (param "RUNTIME")))
(allow process-exec file-read* file-map-executable
    (subpath (param "GAME"))
    (subpath (param "RUNTIME")))
(allow process-exec file-read* file-map-executable file-write*
    (subpath (param "ROOT")))
"#;

/// VNCove reads these folders later without a sandbox, so a link or pipe left in one could
/// make it open something else.
const NO_LINKS: &str = r#"
(deny file-link)
(deny file-write-create (require-any (vnode-type SYMLINK) (vnode-type FIFO)))
"#;

/// The internet and the local network, but nothing listening on this computer. Seatbelt can't
/// tell the local network from the internet.
///
/// IPv4 only. Seatbelt doesn't count an IPv4 address written as IPv6 as "localhost", so with IPv6
/// a game could name this computer in ways that no rule here can refuse.
const NETWORK: &str = r#"
(system-network)
(allow mach-lookup
    (global-name "com.apple.SystemConfiguration.configd")
    (global-name "com.apple.SystemConfiguration.DNSConfiguration"))
(allow network-outbound (remote ip4 "*:*") (literal "/private/var/run/mDNSResponder"))
(deny network-outbound (remote ip4 "localhost:*"))
"#;

/// The profile text. Paths and the marker are parameters, so no folder name is ever parsed.
fn profile(writable: usize, allow_network: bool) -> String {
    let mut text = PROFILE.to_string();
    for i in 0..writable {
        text.push_str(&format!("(allow file-write* (subpath (param \"WRITABLE{i}\")))\n"));
    }
    text.push_str(NO_LINKS);
    if allow_network {
        text.push_str(NETWORK);
    }
    text
}

fn c_path(path: &Path) -> Result<CString, String> {
    CString::new(path.as_os_str().as_bytes()).map_err(|e| e.to_string())
}

/// Start the job under its profile, then stay until the game and everything it started is gone.
pub(super) fn run(
    job: &Job,
    may_start: impl FnOnce(u32) -> bool,
    running: impl FnOnce(),
) -> Result<(), String> {
    let mark = format!("com.vncove.contained.{}", uuid::Uuid::new_v4());
    run_checked(job, &mark, |pid| has_mark(pid, &mark), may_start, running)
}

/// The game's process is held before its first instruction until `in_force` has confirmed that it
/// runs under the profile and `may_start` has agreed. Without both, no part of the game ever runs.
fn run_checked(
    job: &Job,
    mark: &str,
    in_force: impl FnOnce(libc::pid_t) -> bool,
    may_start: impl FnOnce(u32) -> bool,
    running: impl FnOnce(),
) -> Result<(), String> {
    let policy = &job.policy;
    let text = CString::new(profile(policy.writable.len(), policy.allow_network)).map_err(|e| e.to_string())?;
    let mut params: Vec<CString> = Vec::new();
    let mut param = |name: &str, value: CString| {
        params.push(CString::new(name).expect("no NUL in a parameter name"));
        params.push(value);
    };
    param("MARK", CString::new(mark).map_err(|e| e.to_string())?);
    param("ROOT", c_path(&policy.root)?);
    param("GAME", c_path(&policy.game)?);
    param("RUNTIME", c_path(job.runtime.as_deref().unwrap_or(&policy.game))?);
    for (i, dir) in policy.writable.iter().enumerate() {
        param(&format!("WRITABLE{i}"), c_path(dir)?);
    }

    let mut cmd = Command::new(&job.program);
    cmd.args(&job.args)
        .current_dir(&job.cwd)
        .env_clear()
        .envs(super::job_env(job))
        // Cocoa ignores HOME and asks the account database unless this is set.
        .env("CFFIXED_USER_HOME", crate::sandbox::sandbox_home(&policy.root))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let pipe = || io::pipe().map_err(|e| e.to_string());
    let ((mut held, held_in), (go, mut go_in)) = (pipe()?, pipe()?);
    let ends = [held_in.as_raw_fd(), go.as_raw_fd(), go_in.as_raw_fd()];
    // The supervisor's other thread only waits meanwhile, so using the allocator between fork and
    // exec is sound.
    unsafe {
        cmd.pre_exec(move || {
            libc::setsid();
            apply(&text, &params)?;
            hold(ends)
        });
    }
    // `spawn` returns only after exec, so it needs a thread of its own.
    let spawning = std::thread::spawn(move || {
        let child = cmd.spawn();
        drop((held_in, go));
        child
    });
    let mut pid = [0; 4];
    let is_held = held.read_exact(&mut pid).is_ok();
    let pid = libc::pid_t::from_ne_bytes(pid);
    let in_force = is_held && in_force(pid);
    let goes_on = in_force && may_start(pid as u32);
    if goes_on {
        // If this fails, so does the start, which says why.
        let _ = go_in.write_all(&[1]);
    }
    drop(go_in);
    let child = spawning.join().map_err(|_| "macOS couldn’t start the game.".to_string())?;
    if is_held && !in_force {
        return Err("macOS didn’t confirm that the sandbox was applied.".into());
    }
    if is_held && !goes_on {
        return Ok(());
    }
    let mut child = child.map_err(|e| e.to_string())?;
    running();
    let _ = child.wait();
    supervisor::outlast(|| marked_processes(mark).into_iter().map(|pid| pid as u32).collect());
    stop(mark);
    let _ = child.wait();
    Ok(())
}

/// In the new process: say which one it is, then wait for the word to go on. If the supervisor
/// ends without giving it, so does this process.
fn hold([held, go, go_in]: [RawFd; 3]) -> io::Result<()> {
    let mut word = 0u8;
    unsafe {
        // Or this process would wait for itself.
        libc::close(go_in);
        let pid = libc::getpid();
        libc::write(held, (&raw const pid).cast(), 4);
        loop {
            match libc::read(go, (&raw mut word).cast(), 1) {
                1 => return Ok(()),
                -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => {}
                _ => return Err(io::Error::from_raw_os_error(libc::EPERM)),
            }
        }
    }
}

/// Stop everything the game left running.
fn stop(mark: &str) {
    // Freeze everything first, so nothing can start a replacement while it is being stopped.
    loop {
        let left = marked_processes(mark);
        if left.is_empty() {
            return;
        }
        for signal in [libc::SIGSTOP, libc::SIGKILL] {
            for &pid in &left {
                unsafe { libc::kill(pid, signal) };
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[link(name = "sandbox")]
extern "C" {
    fn sandbox_init_with_parameters(
        profile: *const c_char,
        flags: u64,
        parameters: *const *const c_char,
        error: *mut *mut c_char,
    ) -> c_int;
    fn sandbox_check(pid: libc::pid_t, operation: *const c_char, kind: c_int, ...) -> c_int;
}

/// Put the current process under the profile, for good.
fn apply(profile: &CStr, params: &[CString]) -> io::Result<()> {
    let mut list: Vec<*const c_char> = params.iter().map(|p| p.as_ptr()).collect();
    list.push(std::ptr::null());
    let mut error = std::ptr::null_mut();
    match unsafe { sandbox_init_with_parameters(profile.as_ptr(), 0, list.as_ptr(), &mut error) } {
        0 => Ok(()),
        _ => Err(io::Error::from_raw_os_error(libc::EPERM)),
    }
}

/// Whether a process runs under the profile carrying `mark`. Every descendant of the game does,
/// whatever it did to its parent, session or name, because the profile is inherited.
fn has_mark(pid: libc::pid_t, mark: &str) -> bool {
    const GLOBAL_NAME: c_int = 2;
    const NO_REPORT: c_int = 0x4000_0000;
    let may_look_up = |name: &str| {
        let name = CString::new(name).expect("no NUL in a marker");
        unsafe { sandbox_check(pid, c"mach-lookup".as_ptr(), GLOBAL_NAME | NO_REPORT, name.as_ptr()) == 0 }
    };
    let sandboxed = unsafe { sandbox_check(pid, std::ptr::null(), 0) == 1 };
    // A process allowed to look up anything is not ours, so a made-up name must be refused.
    sandboxed && may_look_up(mark) && !may_look_up(&format!("{mark}.absent"))
}

/// Whether this process runs under [`PROFILE`]. Another program's sandbox doesn't count.
pub(super) fn is_inside() -> bool {
    has_mark(unsafe { libc::getpid() }, "com.vncove.contained")
}

fn marked_processes(mark: &str) -> Vec<libc::pid_t> {
    let mut pids = vec![0 as libc::pid_t; 16 * 1024];
    let bytes = (pids.len() * std::mem::size_of::<libc::pid_t>()) as c_int;
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(count.max(0) as usize);
    pids.retain(|&pid| pid > 0 && !is_zombie(pid) && has_mark(pid, mark));
    pids
}

fn is_zombie(pid: libc::pid_t) -> bool {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as c_int;
    let read = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
    };
    read != size || info.pbi_status == libc::SZOMB
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::containment::Policy;

    /// Runs `script`, then leaves a file behind.
    fn job(dir: &Path, script: &str) -> Job {
        let (root, game) = (dir.join("box"), dir.join("Title"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        let args = vec!["-c".into(), format!("{script}\necho ran > '{}'", root.join("ran").display())];
        let policy = Policy { root, game: game.clone(), writable: vec![], allow_network: false };
        Job { program: "/bin/sh".into(), args, cwd: game, env: Default::default(), policy, runtime: None }
    }

    #[test]
    fn no_part_of_a_game_runs_before_its_sandbox_is_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        let (job, ran) = (job(&at, ""), at.join("box/ran"));
        let slow_no = |_| {
            std::thread::sleep(Duration::from_millis(300));
            assert!(!ran.exists(), "it ran before the check");
            false
        };
        assert!(run_checked(&job, "com.vncove.test.none", slow_no, |_| panic!("it was reported as ready"), || ()).is_err());
        std::thread::sleep(Duration::from_millis(300));
        assert!(!ran.exists(), "it ran without a sandbox");
        let not_yet = |_| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(!ran.exists(), "it ran before VNCove answered");
            false
        };
        run(&job, not_yet, || panic!("it was reported as running")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!ran.exists(), "it ran though VNCove had given up");
        run(&job, |_| true, || ()).unwrap();
        assert!(ran.exists(), "the script itself doesn’t work");
    }

    /// More than a pipe holds, so a game would wait for ever if nobody read it.
    #[test]
    fn a_game_can_print_as_much_as_it_likes() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let at = dir.path().canonicalize().unwrap();
        let job = job(&at, "head -c 300000 /dev/zero; head -c 300000 /dev/zero >&2");
        let (done, is_done) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(run(&job, |_| true, || ())));
        let result = is_done.recv_timeout(std::time::Duration::from_secs(20));
        assert!(result.is_ok_and(|r| r.is_ok()) && at.join("box/ran").exists(), "it is stuck");
    }
}
