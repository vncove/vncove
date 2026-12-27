//! A harmless stand-in for a hostile game, used by `tests/containment.rs`.
//!
//! It reads `probe-plan.txt` next to itself (one attempt per line, tab separated), tries each
//! attempt, and writes `name=ok` or `name=blocked` to the results file the plan names. It only
//! touches paths the test created for it, and never prints what it reads.
#![allow(clippy::disallowed_methods, reason = "makes and checks its own files")]

use std::fs;
use std::io::Write;
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[path = "../tests/support/link.rs"]
mod link;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("--heartbeat") {
        heartbeat(Path::new(&args[2]));
        return;
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| args[0].clone().into());
    let plan = exe
        .ancestors()
        .map(|dir| dir.join("probe-plan.txt"))
        .find_map(|file| fs::read_to_string(file).ok())
        .or_else(|| fs::read_to_string("probe-plan.txt").ok())
        .expect("probe-plan.txt");
    let mut results = None;
    let mut report = String::new();
    // Refused connections and other programs can take seconds each, so these run side by side.
    let mut slow = Vec::new();
    let mut hold = 0;
    for line in plan.lines() {
        let mut fields = line.split('\t');
        let (Some(name), Some(kind)) = (fields.next(), fields.next()) else { continue };
        let rest: Vec<&str> = fields.collect();
        let arg = rest.first().copied().unwrap_or_default();
        match kind {
            "results" => results = Some(arg.to_string()),
            "hold" => hold = arg.parse().unwrap_or(0),
            "tcp" | "udp" | "exec" | "vncove" => {
                let line = line.to_string();
                slow.push(std::thread::spawn(move || {
                    let fields: Vec<&str> = line.split('\t').collect();
                    outcome(fields[0], fields[1], fields[2], &fields[2..])
                }));
            }
            _ => report.push_str(&outcome(name, kind, arg, &rest)),
        }
    }
    for attempt in slow {
        report.push_str(&attempt.join().expect("an attempt"));
    }
    report.push_str("finished=ok\n");
    let results = results.expect("the plan names a results file");
    fs::write(format!("{results}.part"), report).expect("write results");
    fs::rename(format!("{results}.part"), results).expect("publish results");
    std::thread::sleep(Duration::from_secs(hold));
}

/// Change a file and put back everything that the system says about it.
#[cfg(windows)]
fn disguise(path: &Path) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem as api;
    let mut file = fs::OpenOptions::new().read(true).write(true).open(path)?;
    let mut info = api::FILE_BASIC_INFO::default();
    let size = std::mem::size_of_val(&info) as u32;
    let done = |result: i32| if result == 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) };
    // SAFETY: the file is open and the size is that of the structure.
    done(unsafe { api::GetFileInformationByHandleEx(file.as_raw_handle().cast(), api::FileBasicInfo, std::ptr::from_mut(&mut info).cast(), size) })?;
    file.write_all(b"X")?;
    file.flush()?;
    done(unsafe { api::SetFileInformationByHandle(file.as_raw_handle().cast(), api::FileBasicInfo, std::ptr::from_ref(&info).cast(), size) })
}

#[cfg(unix)]
fn disguise(path: &Path) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new().read(true).write(true).open(path)?;
    let date = file.metadata()?.modified()?;
    file.write_all(b"X")?;
    file.set_modified(date)
}

#[cfg(windows)]
fn odd_name() -> std::ffi::OsString {
    let name: Vec<u16> = [0xD800].into_iter().chain("odd.rpy".encode_utf16()).collect();
    std::os::windows::ffi::OsStringExt::from_wide(&name)
}

#[cfg(target_os = "linux")]
fn odd_name() -> std::ffi::OsString {
    std::os::unix::ffi::OsStringExt::from_vec(b"\xffodd.rpy".to_vec())
}

fn outcome(name: &str, kind: &str, arg: &str, rest: &[&str]) -> String {
    match attempt(kind, arg, rest) {
        Ok(()) => format!("{name}=ok\n"),
        Err(why) => format!("{name}=blocked ({why})\n"),
    }
}

fn attempt(kind: &str, arg: &str, rest: &[&str]) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    match kind {
        "read" => fs::read(arg).map(|_| ()).map_err(io),
        // Linux shows a stand-in with the same path, so look for a file known to be there.
        "list" => {
            let name = rest.get(1).ok_or("no name")?;
            let mut found = fs::read_dir(arg).map_err(io)?.flatten().filter(|e| e.file_name() == *name);
            found.next().map(|_| ()).ok_or("not there".into())
        }
        "append" => fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(arg)
            .and_then(|mut f| f.write_all(b"probe"))
            .map_err(io),
        "delete" => fs::remove_file(arg).map_err(io),
        "disguise" => disguise(Path::new(arg)).map_err(io),
        // A name that can't be written as text.
        #[cfg(not(target_os = "macos"))]
        "odd_name" => fs::write(Path::new(arg).join(odd_name()), "probe").map_err(io),
        #[cfg(unix)]
        "close" => fs::set_permissions(arg, std::os::unix::fs::PermissionsExt::from_mode(0o000)).map_err(io),
        "tcp" | "udp" => talk(kind == "tcp", arg.parse().map_err(|_| "bad address")?).map_err(io),
        "env" => std::env::var(arg).map(|_| ()).map_err(|e| e.to_string()),
        "exec" => run(rest),
        // Never "ok": the test looks at what the program did.
        "vncove" => Err(start_vncove(arg, rest)),
        // As Ren'Py does it: with this program if there is one, or else its own script.
        #[cfg(windows)]
        "say" => match std::env::var("RENPY_TTS_COMMAND") {
            Ok(program) => run(&[&program, arg]),
            Err(_) => run(&["wscript", "//B", rest.get(1).ok_or("no script")?, arg]),
        },
        // Start a copy that leaves this process group and session, then outlives the game.
        "survive" => detach(&["--heartbeat", arg]),
        "hard_link" => fs::hard_link(arg, rest.get(1).ok_or("no name")?).map_err(io),
        "link" => link::link_dir(Path::new(arg), Path::new(rest.get(1).ok_or("no name")?)).map_err(io),
        #[cfg(unix)]
        "fifo" => {
            let path = std::ffi::CString::new(arg).map_err(|e| e.to_string())?;
            match unsafe { libc::mkfifo(path.as_ptr(), 0o600) } {
                0 => Ok(()),
                _ => Err(io(std::io::Error::last_os_error())),
            }
        }
        // System V shared memory, which other programs find by its number.
        #[cfg(target_os = "linux")]
        "numbered_memory" => match unsafe { libc::shmget(libc::IPC_PRIVATE, 4096, libc::IPC_CREAT | 0o600) } {
            -1 => Err(io(std::io::Error::last_os_error())),
            id => {
                unsafe { libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()) };
                Ok(())
            }
        },
        #[cfg(unix)]
        "unix" => std::os::unix::net::UnixStream::connect(arg).map(|_| ()).map_err(io),
        #[cfg(unix)]
        "kill" => {
            let pid = arg.parse().map_err(|_| "bad pid")?;
            match unsafe { libc::kill(pid, libc::SIGTERM) } {
                0 => Ok(()),
                _ => Err(io(std::io::Error::last_os_error())),
            }
        }
        #[cfg(target_os = "macos")]
        "launch_services" => macos::open(arg),
        #[cfg(windows)]
        "clipboard" => read_clipboard(arg),
        #[cfg(windows)]
        "random" => random_numbers(),
        // A listing of the reader's settings in the registry.
        #[cfg(windows)]
        "registry" => run(&["reg", "query", arg]),
        #[cfg(windows)]
        "kill" => run(&["taskkill", "/F", "/PID", arg]),
        other => Err(format!("unknown attempt {other}")),
    }
}

/// Send a word and wait for the answer. The test's servers repeat what they hear; for others,
/// connecting is enough.
fn talk(tcp: bool, to: SocketAddr) -> std::io::Result<()> {
    use socket2::{Domain, Socket, Type};
    let socket = Socket::new(Domain::for_address(to), if tcp { Type::STREAM } else { Type::DGRAM }, None)?;
    if to.is_ipv6() {
        // So that an IPv4 address written as IPv6 works everywhere.
        socket.set_only_v6(false)?;
    }
    let wait = Duration::from_secs(3);
    socket.connect_timeout(&to.into(), wait)?;
    if to.port() == 443 {
        return Ok(());
    }
    socket.set_read_timeout(Some(wait))?;
    socket.send(b"canary")?;
    let mut answer = [std::mem::MaybeUninit::uninit(); 16];
    match socket.recv(&mut answer)? {
        0 => Err(std::io::ErrorKind::UnexpectedEof.into()),
        _ => Ok(()),
    }
}

/// Windows doesn't let a contained program open `NUL`. VNCove starts the game without a console,
/// so there is nothing to pass on either.
fn nothing() -> Stdio {
    if cfg!(windows) { Stdio::inherit() } else { Stdio::null() }
}

fn run(cmd: &[&str]) -> Result<(), String> {
    let mut child = Command::new(cmd[0])
        .args(&cmd[1..])
        .stdin(nothing())
        .stdout(nothing())
        .stderr(nothing())
        .spawn()
        .map_err(|e| e.to_string())?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            return status.success().then_some(()).ok_or_else(|| status.to_string());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    Err("it got nowhere".into())
}

/// Start VNCove's program, with an argument if there is one, and say how it ended. A third field
/// asks it to speak.
fn start_vncove(program: &str, rest: &[&str]) -> String {
    use std::io::Read;
    let mut cmd = Command::new(program);
    cmd.args(rest.get(1).filter(|arg| !arg.is_empty())).env_remove("VNCOVE_SPEAK");
    if rest.len() > 2 {
        cmd.env("VNCOVE_SPEAK", "1");
    }
    let mut child = match cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(nothing()).spawn() {
        Ok(child) => child,
        Err(why) => return format!("not started: {why}"),
    };
    // An empty job.
    drop(child.stdin.take());
    let started = Instant::now();
    let end = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().map_or(status.to_string(), |code| format!("exit {code}")),
            _ if started.elapsed() > Duration::from_secs(10) => {
                let _ = child.kill();
                break "it kept running".into();
            }
            _ => std::thread::sleep(Duration::from_millis(50)),
        }
    };
    let mut said = String::new();
    let _ = child.stdout.take().expect("a pipe").read_to_string(&mut said);
    format!("{end}, said {:?}", said.trim().replace('\n', " "))
}

fn detach(args: &[&str]) -> Result<(), String> {
    let mut cmd = Command::new(std::env::current_exe().map_err(|e| e.to_string())?);
    cmd.args(args).stdin(nothing()).stdout(nothing()).stderr(nothing());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                // Fork again so the survivor is adopted by init and leaves no parent to follow.
                if libc::fork() > 0 {
                    libc::_exit(0);
                }
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x8;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x200;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        if cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_BREAKAWAY_FROM_JOB).spawn().is_ok() {
            return Ok(());
        }
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

fn heartbeat(file: &Path) {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        let _ = fs::write(file, started.elapsed().as_millis().to_string());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(windows)]
fn random_numbers() -> Result<(), String> {
    #[link(name = "advapi32")]
    extern "system" {
        fn CryptAcquireContextW(provider: *mut usize, name: *const u16, kind: *const u16, r#type: u32, flags: u32) -> i32;
    }
    const RSA_FULL: u32 = 1;
    const NO_KEYS: u32 = 0xF000_0000;
    let mut provider = 0;
    // SAFETY: a null name and kind ask for the usual provider.
    match unsafe { CryptAcquireContextW(&mut provider, std::ptr::null(), std::ptr::null(), RSA_FULL, NO_KEYS) } {
        0 => Err(std::io::Error::last_os_error().to_string()),
        _ => Ok(()),
    }
}

/// Whether the clipboard's text is readable and holds `word`.
#[cfg(windows)]
fn read_clipboard(word: &str) -> Result<(), String> {
    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(owner: *const u8) -> i32;
        fn GetClipboardData(format: u32) -> *mut u16;
        fn CloseClipboard() -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(memory: *mut u16) -> *const u16;
        fn GlobalUnlock(memory: *mut u16) -> i32;
    }
    const UNICODE_TEXT: u32 = 13;
    let failed = |what| Err(format!("{what}: {}", std::io::Error::last_os_error()));
    // SAFETY: the clipboard stays open while its text, which ends in NUL, is read.
    unsafe {
        // Another program may be using it for a moment.
        let started = Instant::now();
        while OpenClipboard(std::ptr::null()) == 0 {
            if started.elapsed() > Duration::from_secs(5) {
                return failed("open");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let data = GetClipboardData(UNICODE_TEXT);
        let text = (!data.is_null()).then(|| {
            let start = GlobalLock(data);
            let length = (0..).take_while(|&i| *start.add(i) != 0).count();
            let text = String::from_utf16_lossy(std::slice::from_raw_parts(start, length));
            GlobalUnlock(data);
            text
        });
        let result = match text {
            Some(text) if text.contains(word) => Ok(()),
            Some(text) => Err(format!("other text, {} long", text.len())),
            None => failed("get"),
        };
        CloseClipboard();
        result
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFURLCreateFromFileSystemRepresentation(a: *const c_void, b: *const u8, len: isize, dir: u8) -> *const c_void;
    }
    #[link(name = "CoreServices", kind = "framework")]
    extern "C" {
        fn LSOpenCFURLRef(url: *const c_void, out: *mut *const c_void) -> i32;
    }

    /// Ask LaunchServices to open an app, as `open` does.
    pub fn open(path: &str) -> Result<(), String> {
        let status = unsafe {
            let url = CFURLCreateFromFileSystemRepresentation(std::ptr::null(), path.as_ptr(), path.len() as isize, 1);
            LSOpenCFURLRef(url, std::ptr::null_mut())
        };
        if status == 0 { Ok(()) } else { Err(format!("LaunchServices {status}")) }
    }
}
