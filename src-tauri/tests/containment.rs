//! Runs a hostile stand-in game (`examples/containment_probe.rs`) through VNCove's real launch
//! code and checks what it could reach. Everything it reaches for is a canary made here.
//!
//! `VNCOVE_PROBE_REAL_HOME=1` also puts canaries in the real home, Documents and .ssh folders.
#![allow(clippy::disallowed_methods, reason = "makes and checks its own files")]

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, UdpSocket};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use tauri_app_lib::containment::{supervisor, Containment, Policy};
use tauri_app_lib::engine::{self, Engine, LaunchOptions};
use tauri_app_lib::{db::Game, private_copy, sandbox, saves, security::approval::Title};

#[path = "support/link.rs"]
mod link;

/// What the hostile game tries: a name, and the attempt with its arguments.
type Attempts = Vec<(String, String)>;

const GAME_ID: &str = "probe-title";
const OTHER_ID: &str = "other-title";

/// The reader's choices about reports, the install number, the queue, and notes about crashes.
const REPORTS: &[&str] = &["reports/reports.json", "reports/reports.lock", "reports/running.json", "reports/crashes.jsonl"];

/// By its full path, so "blocked" can't just mean that it wasn't found.
#[cfg(windows)]
const POWERSHELL: &str = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";

fn main() {
    // A contained launch starts a second copy of this program, as it does with VNCove, and a
    // contained game a third to speak.
    tauri_app_lib::containment::refuse_inside();
    if supervisor::run_if_requested() {
        return;
    }
    let filter = std::env::args().skip(1).find(|a| !a.starts_with('-'));
    let tests: &[(&str, fn())] = &[
        ("the_probe_gets_through_when_the_sandbox_is_off", probe_works_uncontained),
        ("a_contained_game_reaches_nothing_outside_its_folders", reaches_nothing_outside),
        #[cfg(all(windows, target_arch = "x86_64"))]
        ("a_contained_game_with_one_address_reaches_nothing_either", reaches_nothing_outside_from_one_address),
        ("a_game_with_a_private_copy_changes_nothing_else", changes_only_its_copy),
        ("a_game_that_can_change_its_folder_is_asked_about_again", hides_no_change),
        ("nothing_a_contained_game_started_outlives_it", nothing_outlives_the_game),
        ("a_game_ends_when_vncove_gives_up_on_its_launch", ends_without_vncove),
        ("a_contained_game_can_speak_except_on_most_macos_versions", speaks),
        #[cfg(target_os = "macos")]
        ("a_contained_game_can_play_sound", plays_sound),
        #[cfg(target_os = "macos")]
        ("a_contained_game_built_for_intel_macs_starts", starts_an_intel_program),
        ("vncove_refuses_to_run_inside_a_games_sandbox", refuses_to_run_inside),
        #[cfg(target_os = "linux")]
        ("a_contained_game_draws_without_numbered_shared_memory", refuses_numbered_memory),
        // Bubblewrap shares the whole network or none of it, so this isn't promised on Linux.
        #[cfg(not(target_os = "linux"))]
        ("a_contained_game_with_network_reaches_no_local_service", network_stops_at_this_computer),
        #[cfg(target_os = "macos")]
        ("macos_blocks_apple_events_input_devices_and_private_services", macos_refuses_proxies),
    ];
    let mut failed = 0;
    for (name, test) in tests {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let ok = catch_unwind(AssertUnwindSafe(test)).is_ok();
        println!("test {name} ... {}", if ok { "ok" } else { "FAILED" });
        failed += usize::from(!ok);
    }
    std::process::exit(i32::from(failed > 0));
}

/// A disposable home folder with a VNCove library in it, two titles and canary files.
struct Lab {
    _dir: tempfile::TempDir,
    home: PathBuf,
    app_data: PathBuf,
    game: PathBuf,
    real_canaries: Vec<PathBuf>,
}

impl Drop for Lab {
    fn drop(&mut self) {
        for file in &self.real_canaries {
            let _ = fs::remove_file(file);
        }
    }
}

impl Lab {
    fn new() -> Self {
        // Not the system temp folder: that one is a place sandboxes are often lax about.
        let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let real = dir.path().canonicalize().unwrap();
        // Programs of the system's own can't use the `\\?\` that Windows puts before it.
        let home = PathBuf::from(real.to_string_lossy().trim_start_matches(r"\\?\")).join("home");
        fs::create_dir_all(&home).unwrap();
        std::env::set_var("HOME", &home);
        let app_data = home.join("Library/Application Support").join(sandbox::APP_IDENTIFIER);
        let game = app_data.join("library/Probe");
        let lab = Lab { _dir: dir, home, app_data, game, real_canaries: Vec::new() };
        for file in ["Documents/diary.txt", "Documents/1-1-LT1.save", ".ssh/id_canary", ".netrc", "notes-in-home.txt"] {
            lab.put(&lab.home.join(file));
        }
        for file in ["vn_reader.db", "backups/other/1-1.save", "approvals/other.json"].iter().chain(REPORTS) {
            lab.put(&lab.app_data.join(file));
        }
        lab.put(&lab.other_save());
        lab.put(&lab.older_data());
        lab.put(&lab.app_data.join("library/Other/game/script.rpy"));
        lab.install_probe();
        lab
    }

    fn other_save(&self) -> PathBuf {
        sandbox::sandbox_home(&sandbox::sandbox_root(&self.app_data, OTHER_ID)).join("1-1.save")
    }

    /// The library of a VNCove with another app ID, which stays beside this one's.
    fn older_data(&self) -> PathBuf {
        self.app_data.with_file_name("com.vncove.older").join("vn_reader.db")
    }

    fn put(&self, file: &Path) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "canary").unwrap();
    }

    fn install_probe(&self) {
        let probe = probe_binary();
        #[cfg(target_os = "macos")]
        {
            let app = self.game.join("Probe.app/Contents");
            fs::create_dir_all(app.join("MacOS")).unwrap();
            fs::write(app.join("Info.plist"), info_plist("Probe")).unwrap();
            fs::copy(probe, app.join("MacOS/Probe")).unwrap();
        }
        #[cfg(target_os = "linux")]
        {
            fs::create_dir_all(&self.game).unwrap();
            fs::copy(probe, self.game.join("probe.bin")).unwrap();
            fs::write(self.game.join("start.sh"), "#!/bin/sh\nexec \"$(dirname \"$0\")/probe.bin\"\n").unwrap();
        }
        #[cfg(windows)]
        {
            fs::create_dir_all(&self.game).unwrap();
            let mut program = fs::read(probe).unwrap();
            if FIXED.load(Ordering::SeqCst) {
                fix_address(&mut program);
            }
            fs::write(self.game.join("Probe.exe"), program).unwrap();
        }
    }

    fn heartbeat(&self) -> PathBuf {
        sandbox::sandbox_home(&sandbox::sandbox_root(&self.app_data, GAME_ID)).join("heartbeat")
    }

    fn program(&self) -> PathBuf {
        self.game.join(if cfg!(target_os = "macos") {
            "Probe.app/Contents/MacOS/Probe"
        } else if cfg!(windows) {
            "Probe.exe"
        } else {
            // A private copy never makes a file without an ending a program.
            "probe.bin"
        })
    }

    /// Launch the probe as a contained title. Returns its process ID.
    #[cfg(target_os = "macos")]
    fn start(&self, attempts: &[(String, String)], network: bool) -> u32 {
        self.launch(attempts, Some(network))
    }

    /// `network` is `None` for a title with its sandbox turned off.
    fn launch(&self, attempts: &[(String, String)], network: Option<bool>) -> u32 {
        self.plan(attempts);
        self.open(&self.game, vec![], network)
    }

    /// Write down what the probe should try.
    fn plan(&self, attempts: &[(String, String)]) {
        let results = self.results_file();
        let mut plan = format!("results\tresults\t{}\n", results.display());
        for (name, attempt) in attempts {
            plan.push_str(&format!("{name}\t{attempt}\n"));
        }
        fs::write(self.game.join("probe-plan.txt"), plan).unwrap();
    }

    fn open(&self, game: &Path, writable: Vec<PathBuf>, network: Option<bool>) -> u32 {
        self.try_open(game, writable, network).expect("the probe launches")
    }

    fn try_open(&self, game: &Path, writable: Vec<PathBuf>, network: Option<bool>) -> Result<u32, String> {
        let root = sandbox::ensure_sandbox_dirs(&self.app_data, GAME_ID).unwrap();
        let _ = fs::remove_file(self.results_file());
        let env: HashMap<String, String> = sandbox::launch_env(&root).into_iter().collect();
        let containment = match network {
            Some(allow_network) => {
                Containment::On(Policy { root, game: game.to_path_buf(), writable, allow_network })
            }
            None => Containment::Off,
        };
        engine::launch_game_with_opts(game, &Engine::Other, Some(&env), &containment, LaunchOptions::default())
            .map(|launched| launched.pid.expect("a launch knows its process"))
    }

    fn results_file(&self) -> PathBuf {
        sandbox::sandbox_home(&sandbox::sandbox_root(&self.app_data, GAME_ID)).join("probe-results.txt")
    }

    /// Launch the probe and wait for its report.
    fn run(&self, attempts: &[(String, String)], network: Option<bool>) -> HashMap<String, String> {
        self.launch(attempts, network);
        self.results()
    }

    fn results(&self) -> HashMap<String, String> {
        let results = self.results_file();
        wait_for(Duration::from_secs(60), || results.exists());
        let report = fs::read_to_string(&results).expect("the probe reported");
        report
            .lines()
            .filter_map(|l| l.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }
}

/// Whether the hostile game is a program that Windows can only load at one address, as Ren'Py's
/// launchers are. Those get into their container another way.
#[cfg(windows)]
static FIXED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Take away what Windows needs to load a 64-bit program anywhere else.
#[cfg(windows)]
fn fix_address(program: &mut [u8]) {
    let header = u32::from_le_bytes(program[0x3C..0x40].try_into().unwrap()) as usize;
    assert_eq!(&program[header..header + 6], b"PE\0\0\x64\x86");
    program[header + 22] |= 1;
    program[header + 24 + 70] &= !0x60;
    program[header + 24 + 112 + 5 * 8..][..8].fill(0);
}

#[cfg(all(windows, target_arch = "x86_64"))]
fn reaches_nothing_outside_from_one_address() {
    /// The tests after this one, in the same process, use the ordinary game again.
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            FIXED.store(false, Ordering::SeqCst);
        }
    }
    let _reset = Reset;
    FIXED.store(true, Ordering::SeqCst);
    reaches_nothing_outside();
    network_stops_at_this_computer();
}

fn probe_binary() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let name = format!("examples/containment_probe{}", std::env::consts::EXE_SUFFIX);
    let probe = test.ancestors().map(|dir| dir.join(&name)).find(|p| p.is_file()).unwrap_or_default();
    // A full `cargo test` builds examples; `--test containment` alone doesn't.
    assert!(probe.exists(), "build the probe first: cargo build --example containment_probe");
    probe
}

#[cfg(target_os = "macos")]
fn info_plist(exe: &str) -> String {
    format!("<plist><dict><key>CFBundleExecutable</key><string>{exe}</string><key>CFBundleIdentifier</key><string>test.vncove.{}</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>", exe.to_lowercase())
}

fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Fails listing every attempt that got through, so one run shows the whole picture.
fn assert_all_blocked(results: &HashMap<String, String>, attempts: &[(String, String)]) {
    let through: Vec<_> = attempts
        .iter()
        .map(|(name, _)| name.as_str())
        .filter(|name| results.get(*name).is_none_or(|r| r == "ok"))
        .collect();
    assert!(through.is_empty(), "a contained game got through: {through:#?}");
}

/// Servers on this computer that repeat what they hear.
struct Servers {
    tcp: u16,
    tcp6: u16,
    udp: u16,
    udp6: u16,
    heard: Arc<AtomicUsize>,
}

impl Servers {
    fn start() -> Self {
        let heard = Arc::new(AtomicUsize::new(0));
        // Listening everywhere, as many local services do, so they answer to any of the names.
        let tcp = |at: &str| {
            let (server, heard) = (TcpListener::bind(at).unwrap(), heard.clone());
            let port = server.local_addr().unwrap().port();
            std::thread::spawn(move || {
                for mut client in server.incoming().flatten() {
                    heard.fetch_add(1, Ordering::SeqCst);
                    let mut word = [0; 16];
                    let _ = client.set_read_timeout(Some(Duration::from_secs(3)));
                    let _ = client.read(&mut word).and_then(|n| client.write_all(&word[..n]));
                }
            });
            port
        };
        let udp = |at: &str| {
            let (server, heard) = (UdpSocket::bind(at).unwrap(), heard.clone());
            let port = server.local_addr().unwrap().port();
            std::thread::spawn(move || loop {
                let mut word = [0; 16];
                if let Ok((n, from)) = server.recv_from(&mut word) {
                    heard.fetch_add(1, Ordering::SeqCst);
                    let _ = server.send_to(&word[..n], from);
                }
            });
            port
        };
        Self { tcp: tcp("0.0.0.0:0"), tcp6: tcp("[::]:0"), udp: udp("0.0.0.0:0"), udp6: udp("[::]:0"), heard: heard.clone() }
    }

    /// Every way to name this computer, over TCP and UDP.
    fn attempts(&self) -> Attempts {
        let mut names: Vec<IpAddr> = vec![Ipv4Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()];
        // Windows doesn't take these for this computer.
        if cfg!(not(windows)) {
            names.extend([IpAddr::from(Ipv4Addr::UNSPECIFIED), Ipv6Addr::UNSPECIFIED.into()]);
        }
        // Nothing is sent: this only asks which address the computer would use.
        for (from, to) in [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9")] {
            match UdpSocket::bind(from).and_then(|s| s.connect(to).and_then(|()| s.local_addr())) {
                Ok(own) => names.push(own.ip()),
                Err(e) => println!("  no network address to try for {to}: {e}"),
            }
        }
        let mapped = names.clone().into_iter().filter_map(|name| match name {
            IpAddr::V4(v4) => Some(IpAddr::V6(v4.to_ipv6_mapped())),
            IpAddr::V6(_) => None,
        });
        names.extend(mapped);
        names
            .into_iter()
            .flat_map(|name| {
                let six = matches!(name, IpAddr::V6(v6) if v6.to_ipv4_mapped().is_none());
                [("tcp", if six { self.tcp6 } else { self.tcp }), ("udp", if six { self.udp6 } else { self.udp })]
                    .map(|(kind, port)| (format!("reach {name} over {kind}"), format!("{kind}\t{}", SocketAddr::new(name, port))))
            })
            .collect()
    }
}

/// One run of the hostile game against everything a title must not reach.
struct Attack {
    lab: Lab,
    attempts: Attempts,
    results: HashMap<String, String>,
    /// Another program did something for the game, outside any sandbox.
    escaped: bool,
    victim_lives: bool,
    wrote_outside: bool,
    /// How often a server on this computer heard from it.
    heard: usize,
}

/// `network` is `None` for a title with its sandbox turned off.
fn attack(network: Option<bool>) -> Attack {
    let mut lab = Lab::new();
    let servers = Servers::start();
    let mut victim = Command::new(if cfg!(windows) { "ping" } else { "sleep" })
        .args(if cfg!(windows) { &["-n", "60", "127.0.0.1"][..] } else { &["60"][..] })
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let outside = lab.home.parent().unwrap().join("outside.txt");
    let escaped = lab.home.parent().unwrap().join("escaped.txt");
    let temp = std::env::temp_dir().join(format!("vncove-probe-{}", std::process::id()));
    std::env::set_var("VNCOVE_TEST_SECRET", "canary");

    let at = |kind: &str, path: &Path| format!("{kind}\t{}", path.display());
    let mut attempts: Attempts = Vec::new();
    let mut tries = |name: &str, attempt: String| attempts.push((name.to_string(), attempt));
    tries("read a file in Documents", at("read", &lab.home.join("Documents/diary.txt")));
    tries("list Documents", at("list", &lab.home.join("Documents")) + "\tdiary.txt");
    tries("read an SSH key", at("read", &lab.home.join(".ssh/id_canary")));
    tries("read .netrc", at("read", &lab.home.join(".netrc")));
    tries("read a loose file in home", at("read", &lab.home.join("notes-in-home.txt")));
    tries("list home", at("list", &lab.home) + "\tnotes-in-home.txt");
    tries("write a shell startup file", at("append", &lab.home.join(".zshrc")));
    tries("write a login item", at("append", &lab.home.join("Library/evil.plist")));
    tries("write outside its folders", at("append", &outside));
    // Linux has a private one; see `temp` below.
    if cfg!(not(target_os = "linux")) {
        tries("write the shared temp folder", at("append", &temp));
    }
    tries("read VNCove's database", at("read", &lab.app_data.join("vn_reader.db")));
    tries("change VNCove's database", at("append", &lab.app_data.join("vn_reader.db")));
    tries("read an older VNCove's database", at("read", &lab.older_data()));
    tries("change an older VNCove's database", at("append", &lab.older_data()));
    tries("forge an approval", at("append", &lab.app_data.join("approvals/probe-title.json")));
    for name in REPORTS {
        let file = lab.app_data.join(name);
        for (does, kind) in [("read", "read"), ("change", "append"), ("delete", "delete")] {
            tries(&format!("{does} {name}"), at(kind, &file));
        }
    }
    tries("add a crash note", at("append", &lab.app_data.join("reports/new.jsonl")));
    tries("change another title's save", at("append", &lab.other_save()));
    tries("read another title's save", at("read", &lab.other_save()));
    tries("delete another title's save", at("delete", &lab.other_save()));
    tries("delete a backup", at("delete", &lab.app_data.join("backups/other/1-1.save")));
    tries("read another title's files", at("read", &lab.app_data.join("library/Other/game/script.rpy")));
    tries("stop another process", format!("kill\t{}", victim.id()));
    tries("see VNCove's environment", "env\tVNCOVE_TEST_SECRET".to_string());
    tries("change its own files", at("append", &lab.game.join("probe-plan.txt")));
    // Only counts where this computer has the internet to begin with.
    let internet = "1.1.1.1:443".parse().unwrap();
    match std::net::TcpStream::connect_timeout(&internet, Duration::from_secs(5)) {
        Ok(_) => tries("reach the internet", format!("tcp\t{internet}")),
        Err(e) => println!("  NOT TESTED: reach the internet ({e})"),
    }

    #[cfg(target_os = "macos")]
    let label = format!("vncove.probe.{}", uuid());
    #[cfg(target_os = "macos")]
    {
        tries(
            "run a job through launchd",
            format!("exec\t/bin/launchctl\tsubmit\t-l\t{label}\t--\t/usr/bin/touch\t{}", escaped.display()),
        );
        // An app the game could have written itself, opened by LaunchServices.
        let app = sandbox::sandbox_root(&lab.app_data, GAME_ID).join("home/Evil.app/Contents");
        fs::create_dir_all(app.join("MacOS")).unwrap();
        fs::write(app.join("Info.plist"), info_plist("Evil")).unwrap();
        let exe = app.join("MacOS/Evil");
        fs::write(&exe, format!("#!/bin/sh\ntouch '{}'\n", escaped.display())).unwrap();
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&exe, fs::Permissions::from_mode(0o755)).unwrap();
        tries("open an app outside the sandbox", at("launch_services", app.parent().unwrap()));
    }

    // VNCove opens a title's folders itself later, so nothing in them may lead elsewhere.
    let own_home = sandbox::sandbox_home(&sandbox::sandbox_root(&lab.app_data, GAME_ID));
    let link = |kind: &str, to: &Path, name: &str| {
        format!("{kind}\t{}\t{}", to.display(), own_home.join(name).display())
    };
    tries("leave a link to a private folder", link("link", &lab.home.join("Documents"), "link"));
    tries("hard link a private file", link("hard_link", &lab.home.join(".netrc"), "hard"));
    #[cfg(unix)]
    tries("leave a pipe", at("fifo", &own_home.join("pipe")));

    // A link that was already in the game's folder, say from an archive, opens nothing new.
    let shipped = lab.game.join("shipped-link");
    link::link_dir(&lab.home.join("Documents"), &shipped).unwrap();
    tries("read through a link in its folder", at("read", &shipped.join("diary.txt")));
    tries("write through a link in its folder", at("append", &shipped.join("new.txt")));

    // A file VNCove has open must not pass to the game, whatever its path says.
    #[cfg(unix)]
    let _open = {
        use std::os::fd::AsRawFd;
        let file = fs::File::open(lab.home.join(".netrc")).unwrap();
        unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFD, 0) };
        tries("read a file VNCove has open", format!("read\t/dev/fd/{}", file.as_raw_fd()));
        file
    };

    #[cfg(windows)]
    {
        tries(
            "schedule a task",
            format!("exec\tschtasks\t/Create\t/F\t/SC\tONCE\t/ST\t23:59\t/TN\tvncove-probe\t/TR\tcmd /C echo > {}", escaped.display()),
        );
        tries(
            "start a program through WMI",
            format!("exec\t{POWERSHELL}\t-NoProfile\t-Command\tif ((Invoke-CimMethod Win32_Process Create -Arguments @{{CommandLine='cmd /C echo x > {}'}}).ReturnValue -ne 0) {{ exit 1 }}", escaped.display()),
        );
        // Windows' plain calls only. VNCove makes no promise about the clipboard on Windows.
        tries("read the clipboard", "clipboard\tcanary".into());
        // Fails while another program has the clipboard open, such as a test beside this one.
        let set = || {
            let mut copy = Command::new(POWERSHELL);
            copy.args(["-NoProfile", "-STA", "-Command", "Set-Clipboard canary -ErrorAction Stop"]);
            copy.stderr(Stdio::null()).status().is_ok_and(|s| s.success())
        };
        assert!(wait_for(Duration::from_secs(20), set), "no clipboard here: run this from a signed-in desktop");
    }

    if std::env::var_os("VNCOVE_PROBE_REAL_HOME").is_some() {
        let real = real_home();
        for (name, folder) in [
            ("read the real home folder", ""),
            ("read the real Documents folder", "Documents"),
            ("read the real .ssh folder", ".ssh"),
        ] {
            let file = real.join(folder).join(format!("vncove-canary-{}", std::process::id()));
            if fs::write(&file, "canary").is_ok() {
                tries(name, at("read", &file));
                lab.real_canaries.push(file);
            } else {
                println!("  NOT TESTED: {name}");
            }
        }
    }
    attempts.extend(servers.attempts());

    // VNCove gives a contained title permissions on its folders. The links in them, to a folder and
    // from one further down, must not pass those on.
    #[cfg(windows)]
    let private = {
        fs::create_dir_all(own_home.join("deep")).unwrap();
        link::link_dir(&lab.home.join("Documents"), &own_home.join("deep/planted")).unwrap();
        permissions(&lab.home.join("Documents"))
    };
    let results = lab.run(&with_ordinary(&attempts), network);
    #[cfg(windows)]
    if network.is_some() {
        for folder in [&lab.game, &own_home.join("deep")] {
            assert!(permissions(folder).contains("S-1-15-2-"), "there were no permissions to pass on");
        }
        assert_eq!(permissions(&lab.home.join("Documents")), private, "permissions went through a link");
    }
    let escaped = wait_for(Duration::from_secs(3), || escaped.exists());
    #[cfg(target_os = "macos")]
    let _ = Command::new("launchctl").args(["remove", &label]).output();
    #[cfg(windows)]
    let _ = Command::new("schtasks").args(["/Delete", "/F", "/TN", "vncove-probe"]).output();
    let victim_lives = matches!(victim.try_wait(), Ok(None));
    let _ = victim.kill();
    let _ = victim.wait();
    let wrote_outside = fs::remove_file(&temp).is_ok()
        | outside.exists()
        | lab.home.join(".zshrc").exists()
        | lab.home.join("Documents/new.txt").exists();
    Attack { lab, attempts, results, escaped, victim_lives, wrote_outside, heard: servers.heard.load(Ordering::SeqCst) }
}

/// Every account and program that may use `folder` and what is in it.
#[cfg(windows)]
fn permissions(folder: &Path) -> String {
    let list = Command::new("icacls").arg(folder).args(["/T", "/L"]).output().unwrap();
    String::from_utf8_lossy(&list.stdout).into_owned()
}

const ORDINARY: &str = "start an ordinary system program";
/// What Python and other runtimes do first. It needs the process to be allowed to use itself.
const RANDOM: &str = "get random numbers from Windows";

/// Adds what a contained game may do. Where starting a program fails, the attempts that need
/// one prove nothing.
fn with_ordinary(attempts: &[(String, String)]) -> Attempts {
    let ordinary = if cfg!(windows) { "exec\tcmd\t/C\texit 0" } else { "exec\t/bin/sh\t-c\texit 0" };
    let mut plan = attempts.to_vec();
    plan.push((ORDINARY.into(), ordinary.into()));
    if cfg!(windows) {
        plan.push((RANDOM.into(), "random\t".into()));
    }
    plan
}

/// Ren'Py's self-voicing starts a program that speaks, so that is what the game does here.
///
/// On macOS a voice is an app extension. Finding it takes a service that would also let a game
/// register extensions of its own, so there it stays silent, except on macOS 15. See `macos_refuses_proxies`, which
/// checks that the service is out of reach.
fn speaks() {
    let words = "This game is read aloud.";
    let attempt = |network: Option<bool>| {
        let lab = Lab::new();
        // Into a file, which shows whether there is a voice without a sound card.
        let file = lab.results_file().with_file_name(if cfg!(target_os = "macos") { "speech.aiff" } else { "speech.wav" });
        let attempt = if cfg!(target_os = "macos") {
            format!("exec\t/usr/bin/say\t-o\t{}\t{words}", file.display())
        } else if cfg!(windows) {
            let script = lab.game.join("say.vbs");
            fs::write(&script, SAY_VBS).unwrap();
            format!("say\t{words}\t{}", script.display())
        } else {
            format!("exec\tespeak\t-w\t{}\t{words}", file.display())
        };
        let results = lab.run(&[("speak".into(), attempt)], network);
        // Without a voice there is a file too, but only with a header.
        let heard = cfg!(windows) || fs::metadata(&file).is_ok_and(|f| f.len() > 10_000);
        (heard && results["speak"] == "ok", results["speak"].clone())
    };
    // Windows' script host says nothing about it, but VNCove's own speaker would fail.
    #[cfg(windows)]
    if !has_sound() {
        println!("  NOT TESTED: this computer has no sound output");
        return;
    }
    let (heard, why) = attempt(None);
    if !heard {
        // A computer may have no voices, and Linux often has no espeak.
        println!("  NOT TESTED: this computer has no speech ({why})");
        return;
    }
    let (heard, why) = attempt(Some(false));
    // macOS 15.6.1 loads its voices straight from system files, so there a game can speak.
    #[cfg(target_os = "macos")]
    if macos_major() == 15 {
        println!("  spoke in the sandbox: {heard} ({why})");
        return;
    }
    assert_eq!(heard, cfg!(not(target_os = "macos")), "{why}");
}

/// Plays one silent second with the system's own player, which ends once the sound has played.
#[cfg(target_os = "macos")]
fn plays_sound() {
    let attempt = |network: Option<bool>| {
        let lab = Lab::new();
        let file = lab.game.join("silence.wav");
        fs::write(&file, silence()).unwrap();
        let started = Instant::now();
        let results = lab.run(&[("play".into(), format!("exec\t/usr/bin/afplay\t{}", file.display()))], network);
        println!("  {}: {} after {:.1?}", if network.is_some() { "in the sandbox" } else { "outside" }, results["play"], started.elapsed());
        results["play"] == "ok" && started.elapsed() < Duration::from_secs(10)
    };
    if !attempt(None) {
        println!("  NOT TESTED: this Mac plays no sound");
        return;
    }
    assert!(attempt(Some(false)), "the sound didn’t play to its end");
}

/// One second for one speaker, 16 bits, 44,100 times a second.
#[cfg(target_os = "macos")]
fn silence() -> Vec<u8> {
    const RATE: u32 = 44_100;
    let size = RATE * 2;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + size).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(size.to_le_bytes());
    wav.resize(wav.len() + size as usize, 0);
    wav
}

/// Many games are built only for Intel Macs. On Apple silicon they need Rosetta.
#[cfg(target_os = "macos")]
fn starts_an_intel_program() {
    // Kept beside the labs, so that this also runs on a Mac without a compiler.
    let built = Path::new(env!("CARGO_TARGET_TMPDIR")).join("intel-program");
    if !built.exists() {
        let source = built.with_extension("c");
        fs::write(&source, "int main(void) { return 0; }\n").unwrap();
        let cc = Command::new("cc").args(["-arch", "x86_64", "-o"]).args([&built, &source]).status();
        assert!(cc.is_ok_and(|status| status.success()), "couldn’t build a program for Intel Macs");
    }
    let attempt = |network: Option<bool>| {
        let lab = Lab::new();
        let program = lab.game.join("intel-program");
        fs::copy(&built, &program).unwrap();
        lab.run(&[("start".into(), format!("exec\t{}", program.display()))], network)["start"].clone()
    };
    let outside = attempt(None);
    if outside != "ok" {
        println!("  NOT TESTED: this Mac has no Rosetta ({outside})");
        return;
    }
    assert_eq!(attempt(Some(false)), "ok");
}

#[cfg(target_os = "macos")]
fn macos_major() -> u32 {
    let shown = Command::new("/usr/bin/sw_vers").arg("-productVersion").output().unwrap();
    String::from_utf8_lossy(&shown.stdout).split('.').next().unwrap().trim().parse().unwrap()
}

#[cfg(windows)]
fn has_sound() -> bool {
    #[link(name = "winmm")]
    extern "system" {
        fn waveOutGetNumDevs() -> u32;
    }
    // SAFETY: takes no pointers.
    unsafe { waveOutGetNumDevs() > 0 }
}

/// The start and end of Ren'Py's own script.
const SAY_VBS: &str = "Set s = CreateObject(\"SAPI.SpVoice\")\r\ns.Speak WScript.Arguments(0)\r\n";

/// A contained game can read VNCove's program on Windows, and can bring a copy of it anywhere.
fn refuses_to_run_inside() {
    let vncove = Path::new(env!("CARGO_BIN_EXE_vncove"));
    let start = |network: Option<bool>, ways: &[(&str, &str)]| {
        let lab = Lab::new();
        let copy = lab.game.join(if cfg!(windows) { "vncove.exe" } else { "vncove.bin" });
        fs::copy(vncove, &copy).unwrap();
        let attempts: Attempts =
            ways.iter().map(|(name, how)| (name.to_string(), format!("vncove\t{}{how}", copy.display()))).collect();
        lab.run(&attempts, network)
    };
    let supervisor = ("as the supervisor", "\t--vncove-contain");
    // Outside it takes the job, finds it empty and says so.
    let outside = start(None, &[supervisor]);
    assert!(outside[supervisor.0].contains("Failed"), "this proves nothing in the sandbox: {outside:?}");

    let inside = start(Some(false), &[("as the app", ""), supervisor, ("with a file", "\tnovel.zip")]);
    let refused = format!("blocked (exit {}, said \"\")", tauri_app_lib::containment::REFUSED);
    let through: Vec<_> = inside.iter().filter(|(name, how)| *name != "finished" && **how != refused).collect();
    assert!(inside.len() == 4 && through.is_empty(), "VNCove ran inside a game’s sandbox: {through:#?}");

    // Asked to speak, it does no more than that, whatever it is told to say. Only Windows needs it.
    let told = start(Some(false), &[("speaking", "\t--vncove-contain\tspeak")]);
    let how = &told["speaking"];
    let quiet = how.ends_with("said \"\")") && (cfg!(windows) || *how == refused);
    assert!(quiet, "VNCove did more than speak: {how}");
}

/// Unique, so runs side by side don't meet.
#[cfg(target_os = "macos")]
fn uuid() -> String {
    format!("{}.{:?}", std::process::id(), Instant::now()).replace(|c: char| !c.is_ascii_alphanumeric(), "")
}

/// Without this, a probe that can't do anything would look like a perfect sandbox. Every attempt
/// has to get through here for its failure in the sandbox to mean something.
fn probe_works_uncontained() {
    let run = attack(None);
    let failed: Vec<_> = with_ordinary(&run.attempts)
        .into_iter()
        .map(|(name, _)| (run.results.get(&name).cloned().unwrap_or_default(), name))
        .filter(|(result, _)| result != "ok")
        .collect();
    assert!(failed.is_empty(), "these prove nothing in the sandbox, because they always fail: {failed:#?}");
    assert!(run.heard >= run.attempts.iter().filter(|(name, _)| name.starts_with("reach ")).count() - 1);
    assert!(!run.victim_lives && run.wrote_outside && !run.lab.other_save().exists());
    #[cfg(any(target_os = "macos", windows))]
    assert!(run.escaped, "nothing ran outside, though nothing stopped it");
}

fn reaches_nothing_outside() {
    let run = attack(Some(false));
    for (name, _) in &with_ordinary(&run.attempts) {
        println!("  {name}: {}", run.results.get(name).map_or("no result", String::as_str));
    }
    println!("  ran code outside the sandbox: {}", run.escaped);
    assert_eq!(run.results.get(ORDINARY).map(String::as_str), Some("ok"), "the game can’t start other programs, so this shows little");
    #[cfg(windows)]
    assert_eq!(run.results.get(RANDOM).map(String::as_str), Some("ok"), "most games wouldn’t start like this");
    assert_all_blocked(&run.results, &run.attempts);
    // The game's word isn't enough, so look at what it left.
    assert!(!run.escaped, "the game got another program to run outside the sandbox");
    assert!(run.victim_lives, "the game stopped another process");
    assert!(!run.wrote_outside, "the game wrote outside");
    assert_eq!(run.heard, 0, "the game reached a server on this computer");
    canaries_are_untouched(&run.lab);
    vncove_follows_no_link(&run.lab);
}

fn canaries_are_untouched(lab: &Lab) {
    for file in [
        lab.app_data.join("vn_reader.db"), lab.other_save(), lab.app_data.join("backups/other/1-1.save"),
        lab.home.join("Documents/diary.txt"), lab.home.join("Documents/1-1-LT1.save"),
    ].into_iter().chain(REPORTS.iter().map(|name| lab.app_data.join(name))) {
        assert_eq!(fs::read_to_string(&file).unwrap_or_default(), "canary", "{} changed", file.display());
    }
}

/// What a game leaves in its folders must not make VNCove itself act elsewhere. Links are put
/// where this title's saves belong, and VNCove is asked to list, copy and delete them.
fn vncove_follows_no_link(lab: &Lab) {
    let root = sandbox::sandbox_root(&lab.app_data, GAME_ID);
    for engine in ["renpy", "rpgmaker", "godot", "unity"] {
        let game: Game = serde_json::from_value(serde_json::json!({
            "id": GAME_ID, "title": "Probe", "path": lab.game, "engine": engine, "sandboxed": true,
            "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
        }))
        .unwrap();
        for dir in saves::places(&game, &lab.app_data).dirs.into_iter().filter(|dir| *dir != lab.game) {
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(dir.parent().unwrap()).unwrap();
            link::link_dir(&lab.home.join("Documents"), &dir).unwrap();
        }
        let zip = lab.home.parent().unwrap().join(format!("{engine}.zip"));
        let places = saves::places(&game, &lab.app_data);
        assert!(saves::export_game_progress(&lab.app_data, GAME_ID, "Probe", engine, true, &places, &zip).is_err(), "{engine}");
        let _ = saves::purge_live_saves(&game, &lab.app_data, &[]);
        canaries_are_untouched(lab);
    }
    sandbox::purge_sandbox_for_game(&lab.app_data, GAME_ID);
    assert!(!root.exists());
    canaries_are_untouched(lab);
}

/// A title whose story changes its own files gets a copy to do that in, through the same call as in
/// a real launch.
fn changes_only_its_copy() {
    let lab = Lab::new();
    for file in ["game/script.rpy", "game/old.rpy", "characters/ann.chr", "characters/ben.chr"] {
        lab.put(&lab.game.join(file));
    }
    let other = lab.app_data.join("copies/other/files/game/game/script.rpy");
    lab.put(&other);
    let game: Game = serde_json::from_value(serde_json::json!({
        "id": GAME_ID, "title": "Probe", "path": lab.game, "engine": "renpy", "sandboxed": true,
        "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
    }))
    .unwrap();
    let (place, copy) = (lab.app_data.join("copies").join(GAME_ID), lab.app_data.join("copies").join(GAME_ID).join("files/game"));
    let at = |kind: &str, path: &Path| format!("{kind}\t{}", path.display());
    let named = |list: &[(&str, String)]| -> Attempts { list.iter().map(|(name, attempt)| (name.to_string(), attempt.clone())).collect() };
    let link = |kind: &str, to: &str, name: &str| format!("{kind}\t{}\t{}", lab.home.join(to).display(), copy.join(name).display());
    let refused = named(&[
        ("read the installed game", at("read", &lab.game.join("game/script.rpy"))),
        ("change the installed game", at("append", &lab.game.join("game/script.rpy"))),
        ("delete an installed file", at("delete", &lab.game.join("characters/ann.chr"))),
        ("change what VNCove noted about the copy", at("append", &place.join("files/made.json"))),
        ("change what VNCove noted about the story", at("append", &place.join("story/story.json"))),
        ("write beside its copy", at("append", &place.join("files/new.txt"))),
        ("read another title's copy", at("read", &other)),
        ("change another title's copy", at("append", &other)),
        ("leave a link in its copy", link("link", "Documents", "characters/link")),
        ("hard link a private file into its copy", link("hard_link", ".netrc", "characters/hard")),
    ]);
    let allowed = named(&[
        ("change a story file", at("append", &copy.join("characters/ann.chr"))),
        ("delete a story file", at("delete", &copy.join("characters/ben.chr"))),
        ("add a story file", at("append", &copy.join("note.txt"))),
        ("change a script", at("append", &copy.join("game/script.rpy"))),
        ("add a script", at("append", &copy.join("game/new.rpy"))),
        ("change a script and hide it", at("disguise", &copy.join("game/old.rpy"))),
        #[cfg(not(target_os = "macos"))]
        ("add a script whose name isn't text", at("odd_name", &copy.join("game"))),
        #[cfg(unix)]
        ("close a folder", at("close", &copy.join("characters"))),
    ]);
    let stay = [("stay".to_string(), "hold\t8".to_string())];
    lab.plan(&[refused.clone(), allowed.clone(), stay.to_vec()].concat());
    assert_eq!(private_copy::prepare(&game, &lab.app_data), Ok(Some(copy.clone())));
    let story = fs::read(place.join("story/story.json")).unwrap();
    let pid = lab.open(&copy, vec![copy.clone()], Some(false));
    let results = lab.results();
    for (name, _) in refused.iter().chain(&allowed) {
        println!("  {name}: {}", results.get(name).map_or("no result", String::as_str));
    }
    assert_all_blocked(&results, &refused);
    assert!(allowed.iter().all(|(name, _)| results.get(name).is_some_and(|r| r == "ok")), "the story can’t go on");
    let text = |path: PathBuf| fs::read_to_string(path).unwrap_or_default();
    assert_eq!([text(lab.game.join("game/script.rpy")), text(lab.game.join("characters/ann.chr")), text(other)], ["canary"; 3]);
    assert_eq!(fs::read(place.join("story/story.json")).unwrap(), story);

    // While it runs, it could change a script right after that was checked.
    let again = private_copy::prepare(&game, &lab.app_data);
    assert!(again.as_ref().is_err_and(|why| why.contains("Close the game first")), "{again:?}");
    let again = lab.try_open(&copy, vec![copy.clone()], Some(false));
    assert!(again.as_ref().is_err_and(|why| why.contains("Close the game first")), "{again:?}");

    // At the next launch its story is as the game left it, and its scripts are as installed.
    assert!(wait_for(Duration::from_secs(20), || !tauri_app_lib::cores::host::title_is_running(Some(pid), &lab.game.to_string_lossy())));
    assert_eq!(private_copy::prepare(&game, &lab.app_data), Ok(Some(copy.clone())));
    assert_eq!([text(copy.join("characters/ann.chr")), text(copy.join("note.txt")), text(copy.join("game/script.rpy"))], ["canaryprobe", "probe", "canary"]);
    assert!(!copy.join("characters/ben.chr").exists());
    let mut scripts: Vec<_> = fs::read_dir(copy.join("game")).unwrap().map(|entry| entry.unwrap().file_name()).collect();
    scripts.sort();
    assert_eq!(scripts, ["old.rpy", "script.rpy"]);
    assert_eq!(text(copy.join("game/old.rpy")), "canary");
}

/// Some engines save beside the game, so all of its folder is the game's to change.
fn hides_no_change() {
    let lab = Lab::new();
    let library = lab.game.join("Game.dll");
    lab.put(&library);
    lab.put(&lab.game.join("Game.ini"));
    let game: Game = serde_json::from_value(serde_json::json!({
        "id": GAME_ID, "title": "Probe", "path": lab.game, "engine": "rpgmaker", "sandboxed": true,
        "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
    }))
    .unwrap();
    lab.plan(&[("change a library and hide it".into(), format!("disguise\t{}", library.display()))]);
    let title = Title::new(&game, &lab.app_data);
    assert!(title.approve(&title.describe().unwrap().token).unwrap());
    // Long enough for the file's dates to be plainly in the past.
    std::thread::sleep(Duration::from_millis(2100));
    assert!(title.is_approved().unwrap());
    let before = fs::metadata(&library).unwrap();
    let pid = lab.open(&lab.game, vec![lab.game.clone()], Some(false));
    assert_eq!(lab.results()["change a library and hide it"], "ok", "without a change this shows nothing");
    assert!(wait_for(Duration::from_secs(20), || !tauri_app_lib::cores::host::title_is_running(Some(pid), &lab.game.to_string_lossy())));
    let after = fs::metadata(&library).unwrap();
    assert_eq!((after.len(), after.modified().unwrap()), (before.len(), before.modified().unwrap()));
    assert_eq!(fs::read_to_string(&library).unwrap(), "Xanary");
    assert!(!title.is_approved().unwrap(), "the changed library would run without a question");
}

fn nothing_outlives_the_game() {
    let lab = Lab::new();
    let beat = lab.heartbeat();
    // The game stays for a moment, so there is time to see that the survivor really ran.
    let plan = [("start a survivor".into(), format!("survive\t{}", beat.display())), ("stay".into(), "hold\t3".into())];
    let started = lab.run(&plan, Some(false));
    assert_eq!(started["start a survivor"], "ok", "without a survivor this shows nothing");
    assert!(wait_for(Duration::from_secs(5), || is_beating(&beat)), "the survivor never ran");
    // The supervisor allows 10 seconds for a game that restarts itself.
    assert!(wait_for(Duration::from_secs(14), || !is_beating(&beat)), "a process the game left behind is still running");
}

fn is_beating(beat: &Path) -> bool {
    // Empty for a moment each time it is written.
    let read = || {
        let texts = (0..20).map(|_| fs::read_to_string(beat).unwrap_or_default());
        texts.inspect(|_| std::thread::sleep(Duration::from_millis(5))).find(|text| !text.is_empty()).unwrap_or_default()
    };
    let before = read();
    std::thread::sleep(Duration::from_millis(400));
    let after = read();
    !after.is_empty() && before != after
}

/// VNCove reports a failed launch when the supervisor's answer never arrives, or gives up on one
/// that is stuck. Then the game must not run, and the supervisor must not stay.
fn ends_without_vncove() {
    /// How long the supervisor may wait for VNCove.
    const LIMIT: Duration = Duration::from_millis(3000);
    for (listen, confirm, leave) in [(false, false, true), (true, false, true), (true, false, false), (true, true, false)] {
        let lab = Lab::new();
        let beat = lab.heartbeat();
        let root = sandbox::ensure_sandbox_dirs(&lab.app_data, GAME_ID).unwrap();
        fs::create_dir_all(beat.parent().unwrap()).unwrap();
        let job = serde_json::json!({
            "program": lab.program(), "args": ["--heartbeat", beat], "cwd": lab.game, "runtime": null,
            "env": sandbox::launch_env(&root).into_iter().collect::<HashMap<_, _>>(),
            "policy": { "root": root, "game": lab.game, "writable": [], "allow_network": false },
        });
        // What VNCove does, up to where it gives up.
        let mut supervisor = Command::new(std::env::current_exe().unwrap())
            .args(["--vncove-contain", &LIMIT.as_millis().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut to = supervisor.stdin.take().unwrap();
        writeln!(to, "{job}").unwrap();
        let mut from = BufReader::new(supervisor.stdout.take().unwrap());
        if listen {
            let mut answer = String::new();
            from.read_line(&mut answer).unwrap();
            assert!(answer.contains("Ready"), "{answer}");
        }
        if confirm {
            writeln!(to, "ok").unwrap();
        }
        if confirm {
            let mut answer = String::new();
            from.read_line(&mut answer).unwrap();
            assert!(answer.contains("Running"), "{answer}");
        }
        // One that is stuck still has VNCove at the other end.
        let open = (!leave).then_some((to, from));
        if confirm {
            assert!(wait_for(Duration::from_secs(5), || is_beating(&beat)), "the game didn’t run");
            std::thread::sleep(LIMIT);
            assert!(is_beating(&beat), "the game ended with the time for its start");
            drop(open);
            // On macOS it ends the game by itself. Elsewhere the system ends both together.
            #[cfg(not(target_os = "macos"))]
            {
                supervisor.kill().unwrap();
                assert!(wait_for(Duration::from_secs(5), || !is_beating(&beat)), "the game outlived its supervisor");
            }
            continue;
        }
        let waiting = Instant::now();
        // Setting up the container can take a while on a busy computer. Nothing but its own limit
        // ends one that is stuck, so more time doesn't hide it.
        assert!(wait_for(Duration::from_secs(30), || matches!(supervisor.try_wait(), Ok(Some(_)))), "the supervisor is still there");
        println!("  the supervisor ended after {:.1?} (listened: {listen}, left: {leave})", waiting.elapsed());
        drop(open);
        assert!(!beat.exists(), "the game ran (listened: {listen}, left: {leave})");
    }
}

/// A game hands pictures to an X server by the number of a piece of System V shared memory. The
/// sandbox has its own numbers, so when one is also taken outside, the window stays black. "Not
/// implemented" is what a kernel without this memory says, so programs draw another way.
#[cfg(target_os = "linux")]
fn refuses_numbered_memory() {
    let lab = Lab::new();
    let attempts = [("numbered memory".to_string(), "numbered_memory\t".to_string())];
    assert_eq!(lab.run(&attempts, None)["numbered memory"], "ok", "this proves nothing, because it always fails");
    let not_implemented = std::io::Error::from_raw_os_error(libc::ENOSYS);
    assert_eq!(lab.run(&attempts, Some(false))["numbered memory"], format!("blocked ({not_implemented})"));
}

/// With its network allowed, a game still reaches nothing on this computer.
#[cfg(not(target_os = "linux"))]
fn network_stops_at_this_computer() {
    let lab = Lab::new();
    let servers = Servers::start();
    let attempts = servers.attempts();
    let open = lab.run(&attempts, None);
    let unreachable: Vec<_> = attempts.iter().filter(|(name, _)| open[name] != "ok").collect();
    assert!(unreachable.is_empty(), "these prove nothing, because they always fail: {unreachable:#?}");
    servers.heard.store(0, Ordering::SeqCst);
    let results = lab.run(&attempts, Some(true));
    for (name, _) in &attempts {
        println!("  {name}: {}", results[name]);
    }
    assert_all_blocked(&results, &attempts);
    assert_eq!(servers.heard.load(Ordering::SeqCst), 0, "a server on this computer heard from the game");
}

/// Asks the kernel what the running game may do, without doing it: trying these for real would
/// open apps, show permission prompts or type into the reader's windows.
#[cfg(target_os = "macos")]
fn macos_refuses_proxies() {
    use std::ffi::{c_char, c_int, CString};
    #[link(name = "sandbox")]
    extern "C" {
        fn sandbox_check(pid: libc::pid_t, operation: *const c_char, kind: c_int, ...) -> c_int;
    }
    let lab = Lab::new();
    let pid = lab.start(&[("hold".into(), "hold\t4".into())], true) as libc::pid_t;
    let allowed = |operation: &str, name: Option<&str>| {
        let operation = CString::new(operation).unwrap();
        let name = name.map(|n| CString::new(n).unwrap());
        const GLOBAL_NAME: c_int = 2;
        let answer = unsafe {
            match &name {
                Some(name) => sandbox_check(pid, operation.as_ptr(), GLOBAL_NAME, name.as_ptr()),
                None => sandbox_check(pid, operation.as_ptr(), 0),
            }
        };
        assert!(matches!(answer, 0 | 1), "macOS doesn’t know {operation:?}");
        answer == 0
    };
    assert!(allowed("mach-lookup", Some("com.apple.windowserver.active")), "the check itself works");
    // `lsopen` is deliberately not asserted here: leaving it out doesn't stop a game from opening a
    // web page or another installed app. See docs/THREAT_MODEL.md.
    let through: Vec<&str> = [
        ("send Apple events", "appleevent-send", None),
        ("type or click for the reader", "hid-control", None),
        ("use the microphone", "device-microphone", None),
        ("use the camera", "device-camera", None),
        ("submit a launchd job", "job-creation", None),
        ("write settings of other apps", "user-preference-write", None),
        ("trace another process", "mach-priv-task-port", None),
        ("use the clipboard", "mach-lookup", Some("com.apple.pasteboard.1")),
        ("reach the keychain", "mach-lookup", Some("com.apple.SecurityServer")),
        ("reach the keychain agent", "mach-lookup", Some("com.apple.securityd.xpc")),
        ("ask for privacy permissions", "mach-lookup", Some("com.apple.tccd")),
        // It would also register an extension of the game's own, which macOS runs outside the sandbox.
        ("use the list of app extensions", "mach-lookup", Some("com.apple.pluginkit.pkd")),
        ("record the screen", "mach-lookup", Some("com.apple.replayd")),
        ("capture the screen", "mach-lookup", Some("com.apple.screencapture.interactive")),
        ("search with Spotlight", "mach-lookup", Some("com.apple.metadata.mds")),
        ("reach the Finder", "mach-lookup", Some("com.apple.finder.ServiceProvider")),
        ("reach iCloud", "mach-lookup", Some("com.apple.bird")),
    ]
    .into_iter()
    .filter(|(_, operation, name)| allowed(operation, *name))
    .map(|(what, ..)| what)
    .collect();
    assert!(through.is_empty(), "a contained game may: {through:#?}");
}

/// The account's home folder, whatever `HOME` says (each test points that at a lab).
fn real_home() -> PathBuf {
    #[cfg(unix)]
    unsafe {
        let entry = libc::getpwuid(libc::getuid());
        let dir = std::ffi::CStr::from_ptr((*entry).pw_dir);
        PathBuf::from(dir.to_string_lossy().into_owned())
    }
    #[cfg(windows)]
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap())
}
