//! Linux: a new set of namespaces built by Bubblewrap, plus a seccomp filter.
//!
//! The game sees a filesystem holding the system's programs and libraries, its own folders and
//! nothing else: no home folder, no D-Bus, no sockets of other programs. Bubblewrap is what
//! Flatpak uses, needs no root, and is packaged by every major distribution.
//!
//! What stays shared is the display and, when allowed, the network. X11 lets any program watch
//! and control every other X11 window, so wherever a game gets the X11 socket the display is a way
//! out. Most games still need it, on Wayland too; see [`display`].
#![allow(clippy::disallowed_methods, reason = "looks at the system's own files and the session's sockets")]

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::status::Display;
use super::{pulse, Job};

/// Fixed places, so nothing earlier in PATH can stand in for it.
const BWRAP: &[&str] = &["/usr/bin/bwrap", "/bin/bwrap", "/usr/local/bin/bwrap", "/run/current-system/sw/bin/bwrap"];

/// Settings a game's libraries read. Nothing here is personal.
const ETC: &[&str] = &[
    "alternatives", "asound.conf", "alsa", "drirc", "fonts", "glvnd", "group", "ld.so.cache", "ld.so.conf",
    "ld.so.conf.d", "localtime", "nsswitch.conf", "OpenCL", "passwd", "vulkan",
];
const ETC_NETWORK: &[&str] = &["ca-certificates", "hosts", "pki", "resolv.conf", "ssl"];
/// How Mesa finds the graphics card.
const SYS: &[&str] = &["/sys/dev/char", "/sys/devices", "/sys/class/drm", "/sys/bus/pci"];

const NO_BWRAP: &str = "On Linux the sandbox needs Bubblewrap. Install the “bubblewrap” package, then try again.";

/// Try the smallest sandbox there is, so the reader hears about a problem before a launch.
pub(super) fn check() -> Result<(), String> {
    let out = Command::new(bwrap().ok_or(NO_BWRAP)?)
        .args(["--unshare-user", "--unshare-pid", "--unshare-net", "--ro-bind", "/", "/", "--", "/bin/true"])
        .env_clear()
        .stdin(Stdio::null())
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() { Ok(()) } else { Err(explain(String::from_utf8_lossy(&out.stderr).trim())) }
}

fn bwrap() -> Option<&'static Path> {
    BWRAP.iter().map(Path::new).find(|p| p.is_file())
}

/// Looks up a variable of the reader's session.
type Env<'a> = &'a dyn Fn(&str) -> Option<OsString>;

fn here(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

fn runtime_dir(env: Env) -> Option<PathBuf> {
    env("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|p| p.is_absolute())
}

fn socket(path: PathBuf) -> Option<PathBuf> {
    fs::metadata(&path).is_ok_and(|m| m.file_type().is_socket()).then_some(path)
}

fn wayland_socket(env: Env) -> Option<PathBuf> {
    let name = env("WAYLAND_DISPLAY").filter(|n| !n.is_empty())?;
    // An absolute name replaces the runtime folder.
    socket(runtime_dir(env)?.join(name))
}

/// The number and socket of a local X server.
fn x11_socket(env: Env) -> Option<(u32, PathBuf)> {
    let display = env("DISPLAY")?.into_string().ok()?;
    let (host, rest) = display.rsplit_once(':')?;
    let number = rest.split('.').next()?.parse().ok()?;
    if !matches!(host, "" | "unix") {
        return None;
    }
    Some((number, socket(format!("/tmp/.X11-unix/X{number}").into())?))
}

/// Whether a game on the reader's network can reach an X server without a file to go through: by
/// a name that only the network's own namespace keeps apart, or over TCP.
fn x11_on_network(env: Env) -> bool {
    env("DISPLAY").is_some_and(|name| !name.is_empty())
        || fs::read_to_string("/proc/net/unix").is_ok_and(|all| all.contains(" @/tmp/.X11-unix/X"))
}

/// Which other windows a game can reach: those behind the sockets that [`session`] shares, and
/// those it finds itself when it has the network.
pub(super) fn display(network: bool) -> Display {
    display_in(&here, network)
}

fn display_in(env: Env, network: bool) -> Display {
    match (x11_socket(env).is_some() || (network && x11_on_network(env)), wayland_socket(env).is_some()) {
        (false, _) => Display::Separate,
        (true, true) => Display::X11Programs,
        (true, false) => Display::Everything,
    }
}

fn pulse_socket(env: Env) -> Option<PathBuf> {
    let named = env("PULSE_SERVER").and_then(|s| s.into_string().ok()).and_then(|s| Some(PathBuf::from(s.strip_prefix("unix:")?)));
    socket(named.or_else(|| Some(runtime_dir(env)?.join("pulse/native")))?)
}

/// An empty folder that only a game's sandbox has. Its root folder can't be changed from inside, so
/// this tells VNCove's own program where it is. Other containers don't have it.
const INSIDE: &str = "/.vncove-contained";

#[allow(clippy::disallowed_methods, reason = "VNCove’s own name, in a folder no game can change")]
pub(super) fn is_inside() -> bool {
    Path::new(INSIDE).exists()
}

/// Bubblewrap's arguments, in the order it applies them.
#[derive(Default)]
struct Args(Vec<OsString>);

impl Args {
    fn add(&mut self, args: &[&dyn AsRef<OsStr>]) {
        self.0.extend(args.iter().map(|a| a.as_ref().to_os_string()));
    }

    fn same_path(&mut self, how: &str, path: &Path) {
        self.add(&[&how, &path, &path]);
    }
}

fn filesystem(args: &mut Args, job: &Job) {
    args.same_path("--ro-bind", Path::new("/usr"));
    for dir in ["/bin", "/sbin", "/lib", "/lib32", "/lib64", "/libx32"].map(Path::new) {
        match fs::read_link(dir) {
            Ok(target) => args.add(&[&"--symlink", &target, &dir]),
            Err(_) => args.same_path("--ro-bind-try", dir),
        }
    }
    // Where NixOS keeps what others have in /usr.
    for dir in ["/nix/store", "/run/current-system", "/run/opengl-driver"] {
        args.same_path("--ro-bind-try", Path::new(dir));
    }
    let network = if job.policy.allow_network { ETC_NETWORK } else { &[] };
    for name in ETC.iter().chain(network) {
        args.same_path("--ro-bind-try", &Path::new("/etc").join(name));
    }
    for dir in SYS {
        args.same_path("--ro-bind-try", Path::new(dir));
    }
    args.add(&[&"--proc", &"/proc", &"--dev", &"/dev", &"--tmpfs", &"/tmp", &"--tmpfs", &"/run/user"]);
    args.same_path("--dev-bind-try", Path::new("/dev/dri"));
    for entry in fs::read_dir("/dev").into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with("nvidia") {
            args.same_path("--dev-bind-try", &entry.path());
        }
    }
}

/// Display and sound. Returns the variables that point the game at them.
fn session(args: &mut Args, sound: Option<&Path>, env: Env) -> Vec<(&'static str, OsString)> {
    let runtime = PathBuf::from(format!("/run/user/{}", unsafe { libc::getuid() }));
    args.add(&[&"--dir", &runtime]);
    let mut vars = vec![("XDG_RUNTIME_DIR", runtime.clone().into_os_string())];
    if let Some(socket) = wayland_socket(env) {
        args.add(&[&"--ro-bind", &socket, &runtime.join("wayland-0")]);
        vars.push(("WAYLAND_DISPLAY", "wayland-0".into()));
    }
    if let Some((number, socket)) = x11_socket(env) {
        args.same_path("--ro-bind", &socket);
        vars.push(("DISPLAY", format!(":{number}").into()));
        let cookie = env("XAUTHORITY")
            .map(PathBuf::from)
            .or_else(|| Some(Path::new(&env("HOME")?).join(".Xauthority")));
        if let Some(cookie) = cookie.filter(|c| c.is_file()) {
            args.add(&[&"--ro-bind", &cookie, &runtime.join("xauthority")]);
            vars.push(("XAUTHORITY", runtime.join("xauthority").into()));
        }
    }
    if let Some(sound) = sound {
        args.add(&[&"--ro-bind", &sound, &runtime.join("sound")]);
        vars.push(("PULSE_SERVER", format!("unix:{}", runtime.join("sound").display()).into()));
    }
    vars
}

/// A pipe whose ends close on exec unless [`keep`] is called in the child.
fn pipe() -> Result<(File, File), String> {
    let mut ends = [0; 2];
    if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(unsafe { (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1])) })
}

/// Start the job in its own namespaces, stay until the game exits, then end the namespaces.
pub(super) fn run(
    job: &Job,
    may_start: impl FnOnce(u32) -> bool,
    running: impl FnOnce(),
) -> Result<(), String> {
    run_checked(job, has_filter, may_start, running)
}

/// The shell that starts the game is held until `in_force` has confirmed the rules and `may_start`
/// has agreed. Without both, no part of the game ever runs.
fn run_checked(
    job: &Job,
    in_force: impl FnOnce(libc::pid_t) -> bool,
    may_start: impl FnOnce(u32) -> bool,
    running: impl FnOnce(),
) -> Result<(), String> {
    let bwrap = bwrap().ok_or(NO_BWRAP)?;
    let share = tempfile::tempdir().map_err(|e| e.to_string())?;
    let sound = pulse_socket(&here).and_then(|server| {
        let socket = share.path().join("sound");
        Some((UnixListener::bind(&socket).ok()?, socket, server))
    });

    let (mut info, info_in) = pipe()?;
    let (ready, ready_in) = pipe()?;
    let (go, mut go_in) = pipe()?;
    let (filter, mut filter_in) = pipe()?;
    // Smaller than a pipe's buffer, so this can't block.
    filter_in.write_all(&seccomp_filter()).map_err(|e| e.to_string())?;
    drop(filter_in);

    let mut args = Args::default();
    args.add(&[
        &"--unshare-user", &"--unshare-pid", &"--unshare-ipc", &"--unshare-uts", &"--unshare-cgroup-try",
        &"--new-session", &"--die-with-parent", &"--cap-drop", &"ALL",
        &"--info-fd", &info_in.as_raw_fd().to_string(),
        &"--seccomp", &filter.as_raw_fd().to_string(),
    ]);
    if !job.policy.allow_network {
        args.add(&[&"--unshare-net"]);
    }
    filesystem(&mut args, job);
    let session = session(&mut args, sound.as_ref().map(|(_, socket, _)| socket.as_path()), &here);
    args.same_path("--bind", &job.policy.root);
    args.same_path("--ro-bind", &job.policy.game);
    if let Some(runtime) = &job.runtime {
        args.same_path("--ro-bind", runtime);
    }
    for dir in &job.policy.writable {
        args.same_path("--bind", dir);
    }
    args.add(&[&"--dir", &INSIDE, &"--remount-ro", &"/", &"--chdir", &job.cwd, &"--"]);
    // Bubblewrap only gets this far once everything above is in place, so the shell's first
    // word is the proof that it is. The shell also says which rules it runs under itself, since
    // the game takes its place. Then it waits. After that, nothing of ours stays open in the
    // game, and what it prints goes nowhere: nobody would read it from a pipe.
    const ANNOUNCE: &str = r#"
        while read -r line; do case $line in Seccomp:*|NoNewPrivs:*) echo $line;; esac; done </proc/self/status
        echo ready; read -r word; [ "$word" = go ] || exit 1
        exec "$@" </dev/null >/dev/null 2>&1"#;
    args.add(&[&"/bin/sh", &"-c", &ANNOUNCE, &"sh", &job.program]);

    let mut cmd = Command::new(bwrap);
    cmd.args(args.0)
        .args(&job.args)
        .env_clear()
        .envs(super::job_env(job))
        .envs(session)
        .stdin(go)
        .stdout(ready_in)
        .stderr(Stdio::piped());
    let keep = [info_in.as_raw_fd(), filter.as_raw_fd()];
    unsafe {
        cmd.pre_exec(move || {
            for fd in keep {
                if libc::fcntl(fd, libc::F_SETFD, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
        // The namespaces' first process then belongs to us once Bubblewrap itself is gone.
        libc::prctl(libc::PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    // Closes the ends that only the shell uses.
    drop((cmd, info_in, filter));

    // Ends early when Bubblewrap or the shell stops, because then the pipe closes.
    let said: Vec<String> = BufReader::new(ready).lines().map_while(Result::ok).take(3).collect();
    let mut text = String::new();
    let _ = info.read_to_string(&mut text);
    let first = serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|info| info["child-pid"].as_i64())
        .map(|pid| pid as libc::pid_t);
    let end = |child: &mut std::process::Child| {
        let _ = child.kill();
        let _ = child.wait();
        // Without Bubblewrap the namespaces' first process is our child, so its number can't
        // have been reused. Ending it ends every process in there.
        if let Some(pid) = first {
            unsafe {
                if libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) == 0 {
                    libc::kill(pid, libc::SIGKILL);
                    libc::waitpid(pid, std::ptr::null_mut(), 0);
                }
            }
        }
    };
    let is_ready = said == ["NoNewPrivs: 1", "Seccomp: 2", "ready"];
    let Some(pid) = first.filter(|&pid| is_ready && in_force(pid)) else {
        let mut why = String::new();
        end(&mut child);
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut why);
        }
        return Err(explain(why.trim()));
    };
    if may_start(pid as u32) {
        if let Some((listener, _, server)) = sound {
            pulse::serve(listener, server);
        }
        if go_in.write_all(b"go\n").is_ok() {
            running();
        }
        drop(go_in);
        let _ = child.wait();
    }
    end(&mut child);
    Ok(())
}

fn explain(why: &str) -> String {
    if why.contains("uid map") || why.contains("namespace") || why.contains("Operation not permitted") {
        return format!("This system doesn’t let Bubblewrap create a sandbox (user namespaces are restricted). See “Sandbox on Linux” in VNCove’s documentation. Details: {why}");
    }
    format!("Bubblewrap stopped before the sandbox was ready. {why}")
}

/// Whether the kernel reports a seccomp filter and no way to gain privileges for the namespaces'
/// first process. It adds the filter to itself at the same time as the game's shell starts.
fn has_filter(pid: libc::pid_t) -> bool {
    let start = std::time::Instant::now();
    loop {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        if ["Seccomp:\t2", "NoNewPrivs:\t1"].iter().all(|line| status.lines().any(|l| l == *line)) {
            return true;
        }
        if start.elapsed().as_secs() >= 5 {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// Refused with "not permitted". Each would weaken the sandbox, or is a part of the kernel that
/// games don't use and that has often had holes.
const REFUSED: &[libc::c_long] = &[
    // Links and pipes: VNCove opens these folders later without a sandbox.
    libc::SYS_symlinkat, libc::SYS_mknodat,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_symlink,
    #[cfg(target_arch = "x86_64")]
    libc::SYS_mknod,
    // Mounts and new namespaces.
    libc::SYS_mount, libc::SYS_umount2, libc::SYS_pivot_root, libc::SYS_chroot, libc::SYS_unshare,
    libc::SYS_setns, libc::SYS_move_mount, libc::SYS_open_tree, libc::SYS_fsopen, libc::SYS_fsconfig,
    libc::SYS_fsmount, libc::SYS_fspick, libc::SYS_mount_setattr,
    // Other processes' memory and files.
    libc::SYS_ptrace, libc::SYS_process_vm_readv, libc::SYS_process_vm_writev, libc::SYS_kcmp,
    libc::SYS_pidfd_getfd, libc::SYS_name_to_handle_at, libc::SYS_open_by_handle_at,
    // Keyrings and rarely used kernel interfaces. io_uring would also get around this filter.
    libc::SYS_add_key, libc::SYS_request_key, libc::SYS_keyctl, libc::SYS_bpf, libc::SYS_perf_event_open,
    libc::SYS_userfaultfd, libc::SYS_io_uring_setup, libc::SYS_io_uring_enter, libc::SYS_io_uring_register,
    // Administration.
    libc::SYS_acct, libc::SYS_syslog, libc::SYS_quotactl, libc::SYS_swapon, libc::SYS_swapoff,
    libc::SYS_reboot, libc::SYS_kexec_load, libc::SYS_init_module, libc::SYS_finit_module, libc::SYS_delete_module,
];

/// A classic BPF program, as the bytes Bubblewrap reads.
fn seccomp_filter() -> Vec<u8> {
    const LOAD: u16 = 0x20;
    const IF_EQUAL: u16 = 0x15;
    const IF_ANY_BIT: u16 = 0x45;
    const IF_AT_LEAST: u16 = 0x35;
    const RETURN: u16 = 0x06;
    const ALLOW: u32 = 0x7fff_0000;
    const KILL: u32 = 0x8000_0000;
    const REFUSE: u32 = 0x0005_0000;
    // Offsets in `seccomp_data`; arguments are 64-bit and little-endian on both architectures.
    const NUMBER: u32 = 0;
    const ARCH: u32 = 4;
    const FIRST: u32 = 16;
    const SECOND: u32 = 24;
    #[cfg(target_arch = "x86_64")]
    const NATIVE: u32 = 0xC000_003E;
    #[cfg(target_arch = "aarch64")]
    const NATIVE: u32 = 0xC000_00B7;
    const NEW_NAMESPACES: u32 = 0x7E02_0000;

    let mut program: Vec<(u16, u8, u8, u32)> = Vec::new();
    // Another architecture has other call numbers, so its programs are stopped.
    program.extend([(LOAD, 0, 0, ARCH), (IF_EQUAL, 1, 0, NATIVE), (RETURN, 0, 0, KILL), (LOAD, 0, 0, NUMBER)]);
    // x86-64's second table of numbers.
    program.extend([(IF_AT_LEAST, 0, 1, 0x4000_0000), (RETURN, 0, 0, KILL)]);
    for &call in REFUSED {
        program.extend([(IF_EQUAL, 0, 1, call as u32), (RETURN, 0, 0, REFUSE | libc::EPERM as u32)]);
    }
    // "Not implemented" makes libraries use something else. clone3 because its flags are out of a
    // filter's sight; they fall back to clone. shmget because its numbers only count inside the
    // sandbox. An X server looks them up outside, and if one is taken there, the game's window stays
    // black. Refused, they send the picture itself, and shmat and shmctl have nothing to act on.
    for call in [libc::SYS_clone3, libc::SYS_shmget] {
        program.extend([(IF_EQUAL, 0, 1, call as u32), (RETURN, 0, 0, REFUSE | libc::ENOSYS as u32)]);
    }
    program.extend([
        (IF_EQUAL, 0, 4, libc::SYS_clone as u32),
        (LOAD, 0, 0, FIRST),
        (IF_ANY_BIT, 0, 1, NEW_NAMESPACES),
        (RETURN, 0, 0, REFUSE | libc::EPERM as u32),
        (RETURN, 0, 0, ALLOW),
    ]);
    // Typing into the terminal VNCove was started from.
    program.extend([
        (IF_EQUAL, 0, 5, libc::SYS_ioctl as u32),
        (LOAD, 0, 0, SECOND),
        (IF_EQUAL, 1, 0, libc::TIOCSTI as u32),
        (IF_EQUAL, 0, 1, 0x541C), // TIOCLINUX
        (RETURN, 0, 0, REFUSE | libc::EPERM as u32),
        (RETURN, 0, 0, ALLOW),
    ]);
    // Only local, IPv4, IPv6 and netlink sockets.
    program.extend([(IF_EQUAL, 0, 6, libc::SYS_socket as u32), (LOAD, 0, 0, FIRST)]);
    for (left, family) in [libc::AF_UNIX, libc::AF_INET, libc::AF_INET6, libc::AF_NETLINK].into_iter().enumerate() {
        program.push((IF_EQUAL, 4 - left as u8, 0, family as u32));
    }
    program.push((RETURN, 0, 0, REFUSE | libc::EAFNOSUPPORT as u32));
    program.push((RETURN, 0, 0, ALLOW));

    program
        .iter()
        .flat_map(|(code, yes, no, value)| {
            let mut bytes = code.to_ne_bytes().to_vec();
            bytes.extend([*yes, *no]);
            bytes.extend(value.to_ne_bytes());
            bytes
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::containment::Policy;

    /// The page of a title says what a game can reach, so it has to follow the sockets that a
    /// session really has.
    #[test]
    fn what_a_title_is_told_about_the_display_matches_its_sockets() {
        use std::os::linux::net::SocketAddrExt;
        use std::os::unix::net::SocketAddr;
        let run = tempfile::tempdir().unwrap();
        let number = 10_000 + std::process::id() % 50_000;
        let x11 = PathBuf::from(format!("/tmp/.X11-unix/X{number}"));
        fs::create_dir_all(x11.parent().unwrap()).unwrap();
        let names = [
            ("DISPLAY", format!(":{number}.0")),
            ("XDG_RUNTIME_DIR", run.path().display().to_string()),
            ("WAYLAND_DISPLAY", "wayland-test".into()),
        ];
        let env = |name: &str| names.iter().find(|(n, _)| *n == name).map(|(_, value)| value.into());
        let shared = || {
            let mut args = Args::default();
            let env = session(&mut args, None, &env);
            assert_eq!(args.0.contains(&x11.clone().into_os_string()), env.iter().any(|(n, _)| *n == "DISPLAY"));
            ["DISPLAY", "WAYLAND_DISPLAY"].map(|name| env.iter().any(|(n, _)| *n == name))
        };

        assert_eq!((display_in(&env, false), shared()), (Display::Separate, [false, false]));
        let by_path = UnixListener::bind(&x11).unwrap();
        assert_eq!((display_in(&env, false), shared()), (Display::Everything, [true, false]));
        let _wayland = UnixListener::bind(run.path().join("wayland-test")).unwrap();
        assert_eq!((display_in(&env, false), shared()), (Display::X11Programs, [true, true]));
        fs::remove_file(&x11).unwrap();
        drop(by_path);
        assert_eq!((display_in(&env, false), shared()), (Display::Separate, [false, true]));

        // Without a path, only the network leads to it.
        let name = SocketAddr::from_abstract_name(x11.as_os_str().as_encoded_bytes()).unwrap();
        let _by_name = UnixListener::bind_addr(&name).unwrap();
        let no_names = |name: &str| if name == "DISPLAY" { None } else { env(name) };
        assert_eq!(display_in(&no_names, false), Display::Separate);
        assert_eq!(display_in(&no_names, true), Display::X11Programs);
        assert_eq!(display_in(&|_| None, true), Display::Everything);
    }

    /// Runs `script`, then leaves a file behind.
    fn job(dir: &Path, script: &str) -> Job {
        let (root, game) = (dir.join("box"), dir.join("Title"));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&game).unwrap();
        let args = vec!["-c".into(), format!("{script}\necho ran > '{}'", root.join("ran").display())];
        let policy = Policy { root, game: game.clone(), writable: vec![], allow_network: false };
        Job { program: "/bin/sh".into(), args, cwd: game, env: Default::default(), policy, runtime: None }
    }

    #[test]
    fn no_part_of_a_game_runs_before_its_sandbox_is_confirmed() {
        let dir = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let (job, ran) = (job(dir.path(), ""), dir.path().join("box/ran"));
        let slow_no = |_| {
            std::thread::sleep(std::time::Duration::from_millis(300));
            assert!(!ran.exists(), "it ran before the check");
            false
        };
        assert!(run_checked(&job, slow_no, |_| panic!("it was reported as ready"), || ()).is_err());
        std::thread::sleep(std::time::Duration::from_millis(300));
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
