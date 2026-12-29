//! Host process spawn / readiness helpers used by engine cores.
//!
//! Readiness scoring currently biases toward Ren'Py process names
//! (`python`, `renpy`, etc.). A multi-engine host-runtime service can supply
//! launcher hints later; cores remain the place for format-specific logic.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::fs;
use std::collections::HashMap;

use crate::containment::{self, Containment, Job};
use crate::cores::LaunchCtx;
use crate::game_files::{is_mac_leftover, GameFiles};
use crate::tool::tool;

/// Apply +x to one of the title's own files if it isn't already executable (Unix).
#[cfg_attr(not(unix), allow(unused_variables))]
pub fn ensure_executable(files: &GameFiles, path: &Path) {
    #[cfg(unix)]
    let _ = files.set_executable(path);
}

/// Restore Unix permission bits stored in a zip entry when present.
#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "a file VNCove has just unpacked into a new folder of its own")]
pub fn apply_zip_unix_mode(path: &Path, mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        // Drop the file type and setuid, setgid and sticky bits.
        let mode = mode & 0o777;
        if mode != 0 {
            let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
            return;
        }
    }
    // Heuristic for mac bundles & shell launchers when zip lacked modes
    if should_force_executable(path) {
        ensure_executable(&GameFiles::title(path), path);
    }
}

#[cfg(not(unix))]
pub fn apply_zip_unix_mode(_path: &Path, _mode: Option<u32>) {}

#[cfg(unix)]
#[allow(clippy::disallowed_methods, reason = "a file VNCove has just unpacked into a new folder of its own")]
fn should_force_executable(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".sh") || name == "renpy.sh" || name == "linux-x86_64" {
        return true;
    }
    let s = path.to_string_lossy();
    if s.contains(".app/Contents/MacOS") {
        return true;
    }
    if let Ok(mut f) = fs::File::open(path) {
        use std::io::Read;
        let mut buf = [0u8; 4];
        let n = f.read(&mut buf).unwrap_or(0);
        if n >= 2 && buf[0] == b'#' && buf[1] == b'!' {
            return true;
        }
        if n >= 4
            && (buf == [0xfe, 0xed, 0xfa, 0xce]
                || buf == [0xce, 0xfa, 0xed, 0xfe]
                || buf == [0xfe, 0xed, 0xfa, 0xcf]
                || buf == [0xcf, 0xfa, 0xed, 0xfe]
                || buf == [0xca, 0xfe, 0xba, 0xbe])
        {
            return true;
        }
    }
    false
}

/// Fix execute bits on every `.app/Contents/MacOS/*` under a game tree.
pub fn repair_launch_permissions(game_path: &Path) {
    #[cfg(unix)]
    {
        let files = GameFiles::title(game_path);
        // Direct apps on root
        for app in find_app_bundles(game_path) {
            repair_app_bundle(&files, &app);
        }
        // renpy.sh etc.
        for name in ["renpy.sh", "start.sh", "launch.sh"] {
            ensure_executable(&files, &game_path.join(name));
        }
        // If game_path itself is an .app
        if game_path.extension().and_then(|e| e.to_str()) == Some("app") {
            repair_app_bundle(&files, game_path);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = game_path;
    }
}

fn repair_app_bundle(files: &GameFiles, app: &Path) {
    for item in files.items(&app.join("Contents").join("MacOS")) {
        if item.is_file() {
            ensure_executable(files, &item.path());
        }
    }
}

/// Collect .app bundles directly under path (and one level deeper for nested packs).
pub fn find_app_bundles(game_path: &Path) -> Vec<PathBuf> {
    let mut apps = Vec::new();
    let files = GameFiles::title(game_path);
    if files.is_dir(game_path) {
        collect_apps(&files, game_path, 0, 2, &mut apps);
    }
    apps
}

fn collect_apps(files: &GameFiles, dir: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
    if dir.extension().and_then(|e| e.to_str()) == Some("app") {
        out.push(dir.to_path_buf());
        return;
    }
    for p in files.items(dir).iter().filter(|item| item.is_dir()).map(|item| item.path()) {
        if is_mac_leftover(&p) {
            continue;
        }
        if p.extension().and_then(|e| e.to_str()) == Some("app") {
            out.push(p);
        } else if depth < max_depth {
            collect_apps(files, &p, depth + 1, max_depth, out);
        }
    }
}

/// Resolve the main executable inside .app/Contents/MacOS.
/// Prefers Info.plist `CFBundleExecutable`, then renpy-like names; never helpers like zsync.
pub fn app_bundle_executable(files: &GameFiles, app: &Path) -> Option<PathBuf> {
    let macos_dir = app.join("Contents").join("MacOS");
    if !files.is_dir(&macos_dir) {
        return None;
    }

    // The name comes from the game's own plist, so it must stay a plain file name.
    if let Some(name) = read_bundle_executable_name(files, app).filter(|n| !n.contains('/')) {
        let p = macos_dir.join(&name);
        if files.is_file(&p) && !is_mac_leftover(&p) {
            return Some(p);
        }
    }

    // Prefer executable matching .app stem
    if let Some(stem) = app.file_stem().and_then(|s| s.to_str()) {
        let p = macos_dir.join(stem);
        if files.is_file(&p) {
            return Some(p);
        }
    }

    if let Ok(items) = files.list(&macos_dir) {
        let mut programs: Vec<PathBuf> = items
            .iter()
            .filter(|item| item.is_file())
            .map(|item| item.path())
            .filter(|p| !is_helper_binary(p) && !is_mac_leftover(p))
            .collect();
        // Prefer larger names that look like launchers (renpy / game name)
        programs.sort_by(|a, b| {
            let sa = launch_score(a);
            let sb = launch_score(b);
            sb.cmp(&sa)
                .then_with(|| {
                    a.file_name()
                        .map(|n| n.to_string_lossy().len())
                        .unwrap_or(0)
                        .cmp(
                            &b.file_name()
                                .map(|n| n.to_string_lossy().len())
                                .unwrap_or(0),
                        )
                })
        });
        return programs.into_iter().next();
    }
    None
}

fn read_bundle_executable_name(files: &GameFiles, app: &Path) -> Option<String> {
    let plist = app.join("Contents").join("Info.plist");
    let bytes = files.read(&plist).ok()?;
    if let Ok(text) = std::str::from_utf8(&bytes) {
        // Minimal plist scrape for CFBundleExecutable
        let key = "CFBundleExecutable";
        if let Some(idx) = text.find(key) {
            let after = &text[idx + key.len()..];
            // <string>Name</string> after the key
            if let Some(s_tag) = after.find("<string>") {
                let rest = &after[s_tag + "<string>".len()..];
                if let Some(end) = rest.find("</string>") {
                    let name = rest[..end].trim();
                    if !name.is_empty() {
                        return Some(name.to_string());
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        // A binary plist. It is passed on as it was read, not by name.
        let mut plutil = tool("plutil")
            .args(["-extract", "CFBundleExecutable", "raw", "-o", "-", "-"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok()?;
        let _ = std::io::Write::write_all(&mut plutil.stdin.take()?, &bytes);
        let output = plutil.wait_with_output().ok()?;
        let name = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if output.status.success() && !name.is_empty() {
            return Some(name);
        }
    }
    None
}

fn is_helper_binary(path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    name == "zsync"
        || name.starts_with("zsync")
        || name.contains("updater")
        || name.contains("crashpad")
        || name.contains("helper")
        || name.ends_with(".dylib")
        || name.starts_with("lib")
}

fn launch_score(path: &Path) -> i32 {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut score = 0i32;
    if name.contains("renpy") {
        score += 50;
    }
    if name.contains("python") {
        score += 20;
    }
    if name.ends_with(".sh") {
        score -= 10;
    }
    score
}

fn apply_envs(cmd: &mut Command, env: &HashMap<String, String>) {
    for (k, v) in env {
        cmd.env(k, v);
    }
}

/// Result of starting a process: optional OS pid for liveness checks.
#[derive(Debug, Clone)]
pub struct SpawnedProcess {
    pub pid: Option<u32>,
    pub program: String,
    /// The Ren'Py SDK it runs on, when that isn't part of the title.
    pub runtime: Option<PathBuf>,
}

/// Whether a process id is still alive (best-effort).
/// Zombies are treated as dead so a dropped Child that never waited will not stick forever.
pub fn process_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let output = tool("ps")
            .args(["-p", &pid.to_string(), "-o", "stat="])
            .output();
        match output {
            Ok(o) if o.status.success() => {
                let stat = String::from_utf8_lossy(&o.stdout).trim().to_string();
                if stat.is_empty() {
                    return false;
                }
                // Zombie: still “exists” for kill -0, but not really running.
                if stat.contains('Z') {
                    return false;
                }
                true
            }
            _ => false,
        }
    }
    #[cfg(windows)]
    {
        super::windows::is_alive(pid)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = pid;
        false
    }
}

/// Collect pid plus recursive children (best-effort, depth-capped).
fn process_tree(pid: u32) -> Vec<u32> {
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut out = vec![pid];
    let mut i = 0;
    while i < out.len() && out.len() < 64 {
        let parent = out[i];
        i += 1;
        #[cfg(unix)]
        {
            if let Ok(o) = tool("pgrep").args(["-P", &parent.to_string()]).output() {
                if o.status.success() {
                    for line in String::from_utf8_lossy(&o.stdout).lines() {
                        if let Ok(child) = line.trim().parse::<u32>() {
                            if !out.contains(&child) {
                                out.push(child);
                            }
                        }
                    }
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = parent;
        }
    }
    out
}

/// True if any process in the tree is still running.
fn any_in_tree_alive(pid: u32) -> bool {
    process_tree(pid).into_iter().any(process_is_alive)
}

/// A running program, as the system lists it.
pub(super) struct Process {
    pub(super) pid: u32,
    /// Its command line. A program can change this one, first word included.
    pub(super) command: String,
    /// Where the program really is, when the system tells.
    pub(super) program: Option<String>,
}

impl Process {
    #[cfg(unix)]
    fn new(pid: u32, command: &str) -> Self {
        Self { pid, command: command.trim().into(), program: program_path(pid) }
    }

    /// Helpers, install tools and file viewers — not the game UI.
    ///
    /// Judged by the program alone, and only where the system keeps programs: a game's own path,
    /// arguments or name for itself must not be able to hide it.
    fn is_helper(&self) -> bool {
        const HELPERS: &[&str] = &[
            "zsync", "curl", "wget", "rsync", "unzip", "tar", "ditto", "xattr", "codesign", "pip3", "caffeinate",
            "grep", "ps", "plutil",
            // Programs that only show or edit a file, such as a title's log.
            "tail", "head", "less", "more", "cat", "nano", "vi", "vim", "nvim", "gedit", "gnome-text-editor", "kate",
            "nautilus", "dolphin", "nemo", "thunar", "notepad", "explorer",
        ];
        const FOLDERS: &[&str] = &[
            "/bin/", "/sbin/", "/usr/bin/", "/usr/sbin/", "/usr/local/bin/", "/usr/local/cellar/", "/opt/homebrew/",
            "c:/windows/",
        ];
        let command = self.command.to_ascii_lowercase().replace('\\', "/");
        let mut words = command.split_whitespace();
        let claimed = words.next().unwrap_or_default().trim_matches('"');
        let real = self.program.as_ref().map(|path| path.to_ascii_lowercase().replace('\\', "/"));
        let Some((folder, name)) = real.as_deref().unwrap_or(claimed).rsplit_once('/') else { return false };
        if !FOLDERS.iter().any(|f| format!("{folder}/").starts_with(f)) {
            return false;
        }
        // `notepad.exe`, or Debian's `vim.basic`.
        let name = name.split('.').next().unwrap_or(name);
        HELPERS.contains(&name)
            || (name.starts_with("python") && words.next() == Some("-m") && words.next() == Some("pip"))
    }
}

#[cfg_attr(not(unix), allow(unused_variables))]
pub fn pid_is_helper(pid: u32) -> bool {
    #[cfg(unix)]
    {
        if let Ok(output) = tool("ps").args(["-p", &pid.to_string(), "-o", "args="]).output() {
            if output.status.success() {
                return Process::new(pid, &String::from_utf8_lossy(&output.stdout)).is_helper();
            }
        }
    }
    false
}

/// How a title's own processes are recognised in a process list: by its folder, in full. A folder
/// or app name alone also turns up in other programs, chats and other titles.
struct Install {
    /// The title's folder, in every form a command line may show it.
    folders: Vec<String>,
    /// Folders beside it whose names go on after a space, such as `Echo 2` beside `Echo`. A
    /// process list doesn't say where one argument ends, so these are ruled out by name.
    longer: Vec<String>,
    apps: Vec<String>,
}

/// Where titles run from instead of their own folder.
static COPIES: std::sync::Mutex<std::collections::BTreeMap<String, PathBuf>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// Take programs in `folder` for this title's too.
pub fn also_runs_from(game_path: &str, folder: &Path) {
    if let Ok(mut copies) = COPIES.lock() {
        copies.insert(game_path.to_string(), folder.to_path_buf());
    }
}

impl Install {
    #[allow(clippy::disallowed_methods, reason = "only names beside the title, in the reader's own library")]
    fn at(game_path: &str) -> Self {
        let plain = |path: &str| {
            let path = path.to_ascii_lowercase().replace('\\', "/");
            path.strip_prefix("//?/").unwrap_or(&path).trim_end_matches('/').to_string()
        };
        let path = Path::new(game_path);
        let mut folders = vec![plain(game_path)];
        folders.extend(path.canonicalize().ok().map(|p| plain(&p.to_string_lossy())));
        let copy = COPIES.lock().ok().and_then(|copies| copies.get(game_path).cloned());
        folders.extend(copy.iter().map(|copy| plain(&copy.to_string_lossy())));
        folders.extend(copy.and_then(|copy| copy.canonicalize().ok()).map(|copy| plain(&copy.to_string_lossy())));
        // Wine shows its own drive letter for a title installed inside a prefix.
        if let Some((_, inside)) = folders[0].split_once("/drive_c/") {
            folders.push(format!("c:/{inside}"));
        }
        folders.retain(|f| f.contains('/') && f.len() > 1);
        folders.dedup();

        let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
        let own = format!("{} ", name(path));
        let beside = path.parent().and_then(|p| fs::read_dir(p).ok()).into_iter().flatten().flatten();
        let longer = beside.map(|e| name(&e.path())).filter(|n| n.starts_with(&own)).collect();
        Install { folders, longer, apps: find_app_bundles(path).iter().map(|a| name(a)).collect() }
    }

    /// Whether this process is the title's. A command line can hold a relative path, so where the
    /// program really is counts too.
    fn runs_as(&self, process: &Process) -> bool {
        !process.is_helper() && (self.is_named_in(&process.command) || process.program.as_ref().is_some_and(|path| self.is_named_in(path)))
    }

    fn is_named_in(&self, line: &str) -> bool {
        let line = line.to_ascii_lowercase().replace('\\', "/");
        // Where macOS runs a downloaded app from when it is opened outside VNCove.
        if line.contains("/apptranslocation/") && self.apps.iter().any(|app| line.contains(&format!("/d/{app}/"))) {
            return true;
        }
        self.folders.iter().any(|folder| {
            line.match_indices(folder.as_str()).any(|(at, _)| {
                let (before, after) = (&line[..at], &line[at + folder.len()..]);
                let starts = before.chars().next_back().is_none_or(|c| c.is_whitespace() || "\"'=:".contains(c));
                let ends = after.chars().next().is_none_or(|c| c.is_whitespace() || "/\"'".contains(c));
                starts && ends && !(after.starts_with(' ') && self.is_longer_name(folder, after))
            })
        })
    }

    fn is_longer_name(&self, folder: &str, after: &str) -> bool {
        let own = folder.rsplit('/').next().unwrap_or_default();
        self.longer.iter().filter_map(|name| name.strip_prefix(own)).any(|rest| after.starts_with(rest))
    }
}

fn all_processes() -> Vec<Process> {
    #[cfg(unix)]
    {
        let list = tool("ps").args(["-A", "-ww", "-o", "pid=,args="]).output();
        let list = list.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
        let process = |line: &str| {
            let (pid, command) = line.trim_start().split_once(char::is_whitespace)?;
            Some(Process::new(pid.parse().ok()?, command))
        };
        list.lines().filter_map(process).collect()
    }
    #[cfg(windows)]
    {
        super::windows::processes()
    }
    #[cfg(not(any(unix, windows)))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
fn program_path(pid: u32) -> Option<String> {
    let mut buffer = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer is writable for the length given.
    let length = unsafe { libc::proc_pidpath(pid as i32, buffer.as_mut_ptr().cast(), buffer.len() as u32) };
    (length > 0).then(|| String::from_utf8_lossy(&buffer[..length as usize]).into_owned())
}

#[cfg(all(unix, not(target_os = "macos")))]
#[allow(clippy::disallowed_methods, reason = "the system's own list of processes")]
fn program_path(pid: u32) -> Option<String> {
    fs::read_link(format!("/proc/{pid}/exe")).ok().map(|path| path.to_string_lossy().into_owned())
}

/// The running processes that belong to this title, wherever they were started from.
pub fn find_pids_for_game(game_path: &str) -> Vec<u32> {
    let install = Install::at(game_path);
    // VNCove itself is told by its pid: a name or path could be a game's.
    let own = std::process::id();
    all_processes().iter().filter(|p| p.pid != own && install.runs_as(p)).map(|p| p.pid).collect()
}

pub fn find_pid_for_game(game_path: &str) -> Option<u32> {
    find_pids_for_game(game_path).into_iter().next()
}

/// Best-effort: title still open (for clearing “Running” after quit), whether VNCove started it
/// or something else did.
pub fn title_is_running(spawned_pid: Option<u32>, game_path: &str) -> bool {
    spawned_pid.is_some_and(any_in_tree_alive) || !find_pids_for_game(game_path).is_empty()
}

/// macOS: does this unix pid own at least one on-screen window?
/// Uses CoreGraphics Quartz Window Services (requires zero accessibility permissions).
#[cfg(target_os = "macos")]
mod macos_window {
    use std::ffi::c_void;

    type CFArrayRef = *const c_void;
    type CFDictionaryRef = *const c_void;
    type CFStringRef = *const c_void;
    type CFNumberRef = *const c_void;
    type CFIndex = isize;
    type Boolean = u8;

    const K_CGWINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
    const K_CGWINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
    const K_CGNULL_WINDOW_ID: u32 = 0;
    const K_CFNUMBER_SINT64_TYPE: CFIndex = 4;
    const K_CFNUMBER_FLOAT64_TYPE: CFIndex = 6;
    const K_CFSTRING_ENCODING_UTF8: u32 = 0x08000100;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGWindowListCopyWindowInfo(option: u32, relative_to_window: u32) -> CFArrayRef;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFArrayGetCount(the_array: CFArrayRef) -> CFIndex;
        fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: CFIndex) -> *const c_void;
        fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            c_str: *const std::ffi::c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFNumberGetValue(number: CFNumberRef, the_type: CFIndex, value_ptr: *mut c_void) -> Boolean;
        fn CFRelease(cf: *const c_void);
    }

    pub fn pid_has_window(target_pid: u32) -> bool {
        unsafe {
            let options = K_CGWINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CGWINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS;
            let window_list = CGWindowListCopyWindowInfo(options, K_CGNULL_WINDOW_ID);
            if window_list.is_null() {
                return false;
            }

            let pid_key = CFStringCreateWithCString(std::ptr::null(), c"kCGWindowOwnerPID".as_ptr(), K_CFSTRING_ENCODING_UTF8);
            let layer_key = CFStringCreateWithCString(std::ptr::null(), c"kCGWindowLayer".as_ptr(), K_CFSTRING_ENCODING_UTF8);
            let bounds_key = CFStringCreateWithCString(std::ptr::null(), c"kCGWindowBounds".as_ptr(), K_CFSTRING_ENCODING_UTF8);
            let w_key = CFStringCreateWithCString(std::ptr::null(), c"Width".as_ptr(), K_CFSTRING_ENCODING_UTF8);
            let h_key = CFStringCreateWithCString(std::ptr::null(), c"Height".as_ptr(), K_CFSTRING_ENCODING_UTF8);

            let count = CFArrayGetCount(window_list);
            let mut found = false;

            for i in 0..count {
                let dict = CFArrayGetValueAtIndex(window_list, i) as CFDictionaryRef;
                if dict.is_null() {
                    continue;
                }

                // Check PID
                let pid_ref = CFDictionaryGetValue(dict, pid_key as _);
                if pid_ref.is_null() {
                    continue;
                }
                let mut win_pid: i64 = 0;
                if CFNumberGetValue(pid_ref as _, K_CFNUMBER_SINT64_TYPE, &mut win_pid as *mut _ as _) == 0 {
                    continue;
                }
                if win_pid as u32 != target_pid {
                    continue;
                }

                // Check Layer (standard application and fullscreen window levels 0..24)
                let layer_ref = CFDictionaryGetValue(dict, layer_key as _);
                if !layer_ref.is_null() {
                    let mut layer: i64 = 0;
                    if CFNumberGetValue(layer_ref as _, K_CFNUMBER_SINT64_TYPE, &mut layer as *mut _ as _) != 0
                        && !(0..25).contains(&layer)
                    {
                        continue;
                    }
                }

                // Check Bounds
                let bounds_ref = CFDictionaryGetValue(dict, bounds_key as _);
                if !bounds_ref.is_null() {
                    let width_ref = CFDictionaryGetValue(bounds_ref as _, w_key as _);
                    let height_ref = CFDictionaryGetValue(bounds_ref as _, h_key as _);
                    let mut width: f64 = 0.0;
                    let mut height: f64 = 0.0;
                    let has_w = !width_ref.is_null() && CFNumberGetValue(width_ref as _, K_CFNUMBER_FLOAT64_TYPE, &mut width as *mut _ as _) != 0;
                    let has_h = !height_ref.is_null() && CFNumberGetValue(height_ref as _, K_CFNUMBER_FLOAT64_TYPE, &mut height as *mut _ as _) != 0;
                    if has_w && has_h && (width < 40.0 || height < 40.0) {
                        continue;
                    }
                }

                found = true;
                break;
            }

            if !pid_key.is_null() { CFRelease(pid_key as _); }
            if !layer_key.is_null() { CFRelease(layer_key as _); }
            if !bounds_key.is_null() { CFRelease(bounds_key as _); }
            if !w_key.is_null() { CFRelease(w_key as _); }
            if !h_key.is_null() { CFRelease(h_key as _); }
            CFRelease(window_list as _);

            found
        }
    }
}

#[cfg(target_os = "macos")]
pub fn pid_has_window(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    macos_window::pid_has_window(pid)
}

#[cfg(target_os = "windows")]
mod win_window {
    #![allow(clippy::upper_case_acronyms)]
    type HWND = *mut std::ffi::c_void;
    type BOOL = i32;
    type LPARAM = isize;
    type DWORD = u32;

    type WNDENUMPROC = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;

    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(lpEnumFunc: WNDENUMPROC, lParam: LPARAM) -> BOOL;
        fn IsWindowVisible(hWnd: HWND) -> BOOL;
        fn GetWindowThreadProcessId(hWnd: HWND, lpdwProcessId: *mut DWORD) -> DWORD;
    }

    struct SearchState {
        target_pid: u32,
        found: bool,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut SearchState);
        let mut pid: DWORD = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == state.target_pid && IsWindowVisible(hwnd) != 0 {
            state.found = true;
            return 0;
        }
        1
    }

    pub fn pid_has_window(target_pid: u32) -> bool {
        let mut state = SearchState {
            target_pid,
            found: false,
        };
        unsafe {
            EnumWindows(enum_proc, &mut state as *mut SearchState as LPARAM);
        }
        state.found
    }
}

#[cfg(target_os = "windows")]
pub fn pid_has_window(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    win_window::pid_has_window(pid)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub fn pid_has_window(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    if let Ok(output) = tool("xdotool").args(["search", "--pid", &pid.to_string()]).output() {
        if output.status.success() && !output.stdout.is_empty() {
            return true;
        }
    }
    false
}

#[cfg(target_os = "macos")]
pub fn macos_pid_has_window(pid: u32) -> bool {
    pid_has_window(pid)
}

#[cfg(not(target_os = "macos"))]
pub fn macos_pid_has_window(pid: u32) -> bool {
    pid_has_window(pid)
}

/// True if any process in the spawn tree has a window.
pub fn spawn_tree_has_window(spawned_pid: Option<u32>) -> bool {
    let Some(root) = spawned_pid else {
        return false;
    };
    for pid in process_tree(root) {
        if process_is_alive(pid) && pid_has_window(pid) {
            return true;
        }
    }
    false
}

/// Title has actually come up far enough to call “open” / show Running.
/// Checks window existence across spawn tree and game processes, engine process activity, and live spawned process.
pub fn title_appears_ready(spawned_pid: Option<u32>, game_path: &str) -> bool {
    // 1. Direct window on spawned process tree
    if spawn_tree_has_window(spawned_pid) {
        return true;
    }

    // 2. Window on any process matching this game's path (e.g. system open or launcher detached)
    let game_pids = find_pids_for_game(game_path);
    for pid in &game_pids {
        if pid_has_window(*pid) {
            return true;
        }
    }

    // 3. A process of this title that has no window yet
    if !game_pids.is_empty() {
        return true;
    }

    // 4. Live non-helper process in spawned tree
    if let Some(root) = spawned_pid {
        if any_in_tree_alive(root) {
            for p in process_tree(root) {
                if process_is_alive(p) && !pid_is_helper(p) {
                    return true;
                }
            }
        }
    }

    false
}

/// One program of a title, ready to be started.
pub struct Start<'a> {
    pub program: &'a Path,
    pub args: &'a [&'a str],
    pub cwd: &'a Path,
    /// The Ren'Py SDK `program` belongs to, when it isn't part of the title.
    pub runtime: Option<&'a Path>,
}

/// Start a title's program. Every launch ends here, so this is where containment is decided:
/// a title that should be contained is started that way or not at all.
///
/// Clears inherited proxy settings, because rogue `HTTP_PROXY` values break Ren'Py launchers.
pub fn spawn(ctx: &LaunchCtx<'_>, start: Start<'_>) -> Result<SpawnedProcess, String> {
    let is_sh_script = start
        .program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".sh"));
    if let Containment::On(policy) = ctx.containment {
        let job = Job {
            program: start.program.to_path_buf(),
            args: start.args.iter().map(|a| a.to_string()).collect(),
            cwd: start.cwd.to_path_buf(),
            env: ctx.env.cloned().unwrap_or_default(),
            policy: policy.clone(),
            runtime: start.runtime.map(Path::to_path_buf),
        };
        let pid = containment::start(job)?;
        return Ok(SpawnedProcess {
            pid: Some(pid),
            program: format!("{} (sandboxed)", start.program.display()),
            runtime: start.runtime.map(Path::to_path_buf),
        });
    }

    let mut cmd = if is_sh_script {
        let mut c = tool("sh");
        c.arg(start.program);
        c
    } else {
        Command::new(start.program)
    };
    cmd.args(start.args).current_dir(start.cwd);
    strip_proxy_env(&mut cmd);
    if let Some(e) = ctx.env {
        apply_envs(&mut cmd, e);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Couldn’t start {}: {e}", start.program.display()))?;
    let pid = child.id();
    // Collect it when it exits, so it doesn't stay behind as a zombie.
    std::thread::spawn(move || child.wait());
    Ok(SpawnedProcess {
        pid: Some(pid),
        program: start.program.display().to_string(),
        runtime: start.runtime.map(Path::to_path_buf),
    })
}

/// Start a launcher that is part of the title's own folder.
pub fn spawn_own(ctx: &LaunchCtx<'_>, program: &Path, args: &[&str], cwd: &Path) -> Result<SpawnedProcess, String> {
    spawn(ctx, Start { program, args, cwd, runtime: None })
}

fn strip_proxy_env(cmd: &mut Command) {
    for key in [
        "http_proxy",
        "https_proxy",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "all_proxy",
        "NO_PROXY",
        "no_proxy",
    ] {
        cmd.env_remove(key);
    }
}

/// Gatekeeper's quarantine flag, read and written directly because the `xattr` command follows
/// links when it works through a folder. Every other attribute (Finder tags, resource forks,
/// signatures) is left alone.
#[cfg(target_os = "macos")]
mod quarantine {
    use std::ffi::CString;
    use std::fs::File;
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const NAME: &std::ffi::CStr = c"com.apple.quarantine";

    fn c(path: &Path) -> Option<CString> {
        CString::new(path.as_os_str().as_bytes()).ok()
    }

    pub fn get(path: &Path) -> Option<String> {
        let (path, mut value) = (c(path)?, [0u8; 1024]);
        // SAFETY: both names end in NUL and the buffer is as long as stated.
        let length = unsafe {
            libc::getxattr(path.as_ptr(), NAME.as_ptr(), value.as_mut_ptr().cast(), value.len(), 0, libc::XATTR_NOFOLLOW)
        };
        let flag = String::from_utf8_lossy(value.get(..usize::try_from(length).ok()?)?).trim_end().to_string();
        (!flag.is_empty()).then_some(flag)
    }

    pub fn set(item: &File, flag: &str) {
        // SAFETY: the file is open, the name ends in NUL and the value is as long as stated.
        unsafe { libc::fsetxattr(item.as_raw_fd(), NAME.as_ptr(), flag.as_ptr().cast(), flag.len(), 0, 0) };
    }

    pub fn clear(item: &File) {
        // SAFETY: the file is open and the name ends in NUL.
        unsafe { libc::fremovexattr(item.as_raw_fd(), NAME.as_ptr(), 0) };
    }
}

/// `path` and everything in it that isn't a link.
#[cfg(any(target_os = "macos", windows))]
fn everything_in(path: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
    let walk = GameFiles::title(path).walk(path).ok();
    walk.into_iter().flatten().flatten().filter(|e| !e.file_type().is_symlink())
}

/// Do `note` to `path` and everything in it that is only the title's own, where `wanted`.
#[cfg(target_os = "macos")]
fn note_all(path: &Path, wanted: impl Fn(&Path) -> bool, note: impl Fn(&fs::File)) {
    let files = GameFiles::title(path);
    everything_in(path).filter(|item| wanted(item.path())).filter_map(|i| files.open_to_note(i.path()).ok()).for_each(|f| note(&f));
}

/// The quarantine flag macOS put on a downloaded file, if any.
#[cfg(target_os = "macos")]
pub fn quarantine_flag(path: &Path) -> Option<String> {
    quarantine::get(path)
}

/// Copy a ZIP's quarantine flag to everything unpacked from it, as Finder does. VNCove's own
/// unpacking drops the flag, which would open the game without asking the reader.
#[cfg(target_os = "macos")]
pub fn carry_quarantine(from: &Path, to: &Path) {
    if let Some(flag) = quarantine_flag(from) {
        note_all(to, |_| true, |item| quarantine::set(item, &flag));
    }
}

/// Flag a file VNCove downloaded itself, as a browser would.
#[cfg(target_os = "macos")]
pub fn mark_downloaded(path: &Path) {
    let now = chrono::Utc::now().timestamp();
    if let Ok(file) = crate::game_files::chosen::open(path) {
        quarantine::set(&file, &format!("0081;{now:08x};VNCove;"));
    }
}

/// The Mark of the Web: what Windows notes beside a file that came from the internet, if it did.
#[cfg(windows)]
#[allow(clippy::disallowed_methods, reason = "a stream of a file the reader chose or `GameFiles` found")]
pub fn mark_of_the_web(path: &Path) -> Option<String> {
    let text = fs::read_to_string(web_mark_stream(path)).ok()?;
    let zone = text.lines().find_map(|line| line.trim().strip_prefix("ZoneId="))?.parse::<u32>().ok()?;
    // 3 is the internet, 4 a site the reader restricted.
    (zone >= 3).then_some(text)
}

#[cfg(windows)]
fn web_mark_stream(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    name.into()
}

/// Copy a ZIP's mark to the programs unpacked from it, as Explorer does, so Windows still warns
/// when one is opened outside VNCove.
#[cfg(windows)]
pub fn carry_quarantine(from: &Path, to: &Path) {
    if let Some(mark) = mark_of_the_web(from) {
        mark_programs(to, &mark);
    }
}

/// Mark a file VNCove downloaded itself, as a browser would.
#[cfg(windows)]
#[allow(clippy::disallowed_methods, reason = "VNCove's own download")]
pub fn mark_downloaded(path: &Path) {
    let _ = fs::write(web_mark_stream(path), "[ZoneTransfer]\r\nZoneId=3\r\n");
}

#[cfg(windows)]
#[allow(clippy::disallowed_methods, reason = "a stream of a file `everything_in` found")]
fn mark_programs(folder: &Path, mark: &str) {
    const PROGRAMS: &[&str] = &["bat", "cmd", "dll", "exe", "hta", "js", "lnk", "msi", "ps1", "scr", "vbs"];
    let files = GameFiles::title(folder);
    for item in everything_in(folder).filter(|e| e.file_type().is_file()) {
        let extension = item.path().extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
        let is_program = extension.is_some_and(|e| PROGRAMS.contains(&e.as_str()));
        if is_program && files.open_to_note(item.path()).is_ok() {
            let _ = fs::write(web_mark_stream(item.path()), mark);
        }
    }
}

/// True when `path` or anything inside it is quarantined.
#[cfg(target_os = "macos")]
pub fn has_quarantined_files(path: &Path) -> bool {
    everything_in(path).any(|item| quarantine::get(item.path()).is_some())
}

/// Start a macOS `.app` by running its main program. LaunchServices (`open`) is never used,
/// because an app it starts is outside the sandbox and out of VNCove's sight.
pub fn open_macos_app(ctx: &LaunchCtx<'_>, app: &Path, args: &[&str]) -> Result<SpawnedProcess, String> {
    let files = GameFiles::title(ctx.game_path);
    repair_app_bundle(&files, app);
    let exe = app_bundle_executable(&files, app)
        .ok_or("Couldn’t find this app’s main program. Try importing the title again.")?;
    ensure_executable(&files, &exe);
    spawn_own(ctx, &exe, args, app)
}

/// Remove `com.apple.quarantine` so an unsigned game can launch. Call this only when a title
/// is being opened: until then the flag records that the reader hasn't approved it (see
/// `security::approval`).
#[cfg(target_os = "macos")]
pub fn clear_quarantine(path: &Path) {
    note_all(path, |item| quarantine::get(item).is_some(), quarantine::clear);
}

/// Find first plausible Windows .exe under an install root (not Ren'Py-specific).
pub fn find_windows_exe(game_path: &Path) -> Option<PathBuf> {
    find_first_exe(game_path)
}

pub fn find_first_exe(game_path: &Path) -> Option<PathBuf> {
    let mut programs: Vec<PathBuf> = GameFiles::title(game_path).items(game_path).iter().map(|item| item.path()).collect();
    programs.retain(|path| path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("exe")) && !is_mac_leftover(path));
    let game = programs.iter().find(|path| !is_helper_program(path));
    // With nothing else to open, "Install" may be part of the title after all.
    game.or_else(|| programs.iter().find(|path| helper_kind(path) == Some(Helper::Installer { has_other_words: true }))).cloned()
}

#[derive(PartialEq)]
enum Helper {
    /// Told only by "install" or "installer", which a title may also have.
    Installer { has_other_words: bool },
    Other,
}

/// Whether a program beside a game installs, removes or watches it, or is one that macOS left there.
/// Import and opening a game both go by this, so they agree on where the game is.
pub(crate) fn is_helper_program(path: &Path) -> bool {
    match helper_kind(path) {
        None => is_mac_leftover(path),
        // A game often lies in a folder of its own name.
        Some(Helper::Installer { has_other_words: true }) => {
            let key = |name: Option<&std::ffi::OsStr>| crate::scanner::title_extract::normalize_key(&name.unwrap_or_default().to_string_lossy());
            !key(path.parent().and_then(Path::file_name)).starts_with(&key(path.file_stem()))
        }
        Some(_) => true,
    }
}

/// Goes by whole words where a title could hold the same letters, such as "Crash Course".
fn helper_kind(path: &Path) -> Option<Helper> {
    let stem = path.file_stem()?.to_string_lossy();
    let words = name_words(&stem);
    let lower = stem.to_lowercase();
    let joined = lower.replace(['_', '-', '.'], "");
    let is_helper = lower.contains("setup")
        || ["crashhandler", "crashpad", "crashreport", "crashsender", "crash handler", "crash reporter"].iter().any(|name| joined.contains(name))
        || words.iter().any(|word| {
            ["unins", "uninst"].contains(&word.as_str())
                || ["uninstall", "uninstaller", "redist", "redistributable"].iter().any(|end| word.ends_with(end))
        });
    if is_helper {
        return Some(Helper::Other);
    }
    let installs = |word: &String| word == "install" || word.ends_with("installer");
    words.iter().any(installs).then(|| Helper::Installer { has_other_words: words.len() > 1 || words[0].len() > "installer".len() })
}

/// The words of a file name in lower case: `PaperBoat_x64` is paper, boat, x and 64.
fn name_words(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut last = ' ';
    for c in name.chars() {
        if !c.is_alphanumeric() || (last.is_lowercase() && c.is_uppercase()) || last.is_numeric() != c.is_numeric() {
            words.push(String::new());
        }
        if c.is_alphanumeric() {
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
        last = c;
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Locate Wine / wine64 / CrossOver / Game Porting Toolkit style binaries.
#[allow(clippy::disallowed_methods, reason = "where the reader's own programs are")]
pub fn find_wine_binary() -> Option<PathBuf> {
    let candidates = [
        "wine64",
        "wine",
        "/opt/homebrew/bin/wine64",
        "/opt/homebrew/bin/wine",
        "/usr/local/bin/wine64",
        "/usr/local/bin/wine",
        "/Applications/Wine Stable.app/Contents/Resources/wine/bin/wine64",
        "/Applications/Wine Stable.app/Contents/Resources/wine/bin/wine",
        "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/bin/wine",
    ];
    for c in candidates {
        let p = PathBuf::from(c);
        if p.exists() {
            return Some(p);
        }
        // which
        if !c.contains('/') {
            if let Ok(output) = tool("which").arg(c).output() {
                if output.status.success() {
                    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(PathBuf::from(s));
                    }
                }
            }
        }
    }
    None
}

/// Why a Windows game that needs Wine isn't started while its sandbox is on.
pub const WINE_NOT_CONTAINED: &str = "This Windows game needs Wine, and VNCove can’t sandbox Wine. It would run with full access to your files. Turn Sandbox off for this title only if you trust where it came from.";

/// Run a Windows .exe through Wine, in the title's own Wine prefix.
pub fn launch_windows_exe_on_host(ctx: &LaunchCtx<'_>, exe: &Path) -> Result<SpawnedProcess, String> {
    if let Containment::On(_) = ctx.containment {
        return Err(WINE_NOT_CONTAINED.into());
    }
    let wine = find_wine_binary().ok_or_else(|| {
        "This title looks like a Windows build. Install Wine, Whisky, or CrossOver to run it on this Mac.".to_string()
    })?;
    let mut cmd = Command::new(&wine);
    cmd.arg(exe).current_dir(ctx.game_path);
    if let Some(env_map) = ctx.env {
        apply_envs(&mut cmd, env_map);
    }
    if let Some(prefix) = &ctx.opts.wine_prefix {
        cmd.env("WINEPREFIX", prefix);
        cmd.env("WINEARCH", "win64");
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Wine launch failed: {e}"))?;
    let pid = child.id();
    std::thread::spawn(move || child.wait());
    Ok(SpawnedProcess {
        pid: Some(pid),
        program: format!("{} {}", wine.display(), exe.display()),
        runtime: None,
    })
}

/// Shared cross-platform launch for engines without a custom runtime host (Placeholder, Godot, Unity).
pub fn launch_generic(
    ctx: &LaunchCtx<'_>,
    args: &[&str],
    label: &str,
) -> Result<SpawnedProcess, String> {
    let game_path = ctx.game_path;
    let files = GameFiles::title(game_path);
    if !files.exists(game_path) {
        return Err("This title’s folder is missing.".into());
    }
    #[cfg(target_os = "macos")]
    if let Some(app) = find_app_bundles(game_path).first() {
        return open_macos_app(ctx, app, args);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(exe) = find_windows_exe(game_path) {
            return spawn_own(ctx, &exe, args, game_path);
        }
        Err(format!("Couldn’t find a Windows executable for this {label}."))
    }
    #[cfg(unix)]
    {
        for name in ["renpy.sh", "start.sh", "launch.sh", "run.sh"] {
            let sh = game_path.join(name);
            if files.is_file(&sh) {
                ensure_executable(&files, &sh);
                return spawn_own(ctx, &sh, args, game_path);
            }
        }
        #[cfg(target_os = "linux")]
        if let Some(exe) = find_linux_binary(game_path) {
            ensure_executable(&files, &exe);
            return spawn_own(ctx, &exe, args, game_path);
        }
        #[cfg(target_os = "macos")]
        if let Some(exe) = find_windows_exe(game_path) {
            return launch_windows_exe_on_host(ctx, &exe);
        }
        Err(format!("Couldn’t find a launcher for this {label} on this system."))
    }
}

/// The program Unity and Godot export for Linux, such as `Title.x86_64`.
#[cfg(target_os = "linux")]
fn find_linux_binary(game_path: &Path) -> Option<PathBuf> {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
    let mut found: Vec<PathBuf> = GameFiles::title(game_path)
        .items(game_path)
        .iter()
        .filter(|item| item.is_file())
        .map(|item| item.path())
        .filter(|p| p.extension().is_some_and(|e| e == arch) && !is_mac_leftover(p))
        .collect();
    found.sort();
    found.into_iter().next()
}

#[cfg(test)]
mod tests {
    #[test]
    fn programs_that_only_help_a_game_are_told_from_games() {
        let is_helper = |name: &str| is_helper_program(&Path::new("Pack").join(name));
        for helper in [
            "install.exe", "INSTALL.EXE", "Installer.exe", "Font Installer.exe", "FontInstaller.exe", "fontinstaller.exe",
            "install_fonts.sh", "Paper Boat Install.exe", "setup.exe", "PaperBoatSetup.exe", "setup_paper_boat_1.0.exe", "dxwebsetup.exe",
            "unins000.exe", "uninst.exe", "Uninstall Paper Boat.exe", "PaperBoatUninstaller.exe",
            "UnityCrashHandler64.exe", "crashpad_handler.exe", "CrashReportClient.exe", "crash_reporter.exe", "Crash Reporter.exe",
            "vc_redist.x64.exe", "vcredist_x86.exe", "VC_redist.x64.exe", "._Paper Boat.exe",
        ] {
            assert!(is_helper(helper), "{helper}");
        }
        for game in [
            "Paper Boat.exe", "Crash Course.exe", "Crash.exe", "Crash Pad.exe", "Installation Nine.exe", "Reinstalled.exe",
            "Uninstalled.exe", "Uninspired.exe", "Redistribution Day.exe", "start.sh", "Some Game.arm64",
        ] {
            assert!(!is_helper(game), "{game}");
        }
        // The folder of a game has its name, which an installer doesn't share.
        for (folder, program) in [("The Last Install", "The Last Install.exe"), ("TheInstaller-1.0-pc", "The Installer.exe")] {
            assert!(!is_helper_program(&Path::new(folder).join(program)), "{program}");
        }
        assert!(is_helper_program(Path::new("install/install.exe")));
    }

    #[test]
    fn an_installer_is_opened_only_if_there_is_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("Art Install.exe"), "x").unwrap();
        fs::write(dir.path().join("install.exe"), "x").unwrap();
        fs::write(dir.path().join("unins000.exe"), "x").unwrap();
        // It may be the name of the game.
        assert_eq!(find_windows_exe(dir.path()), Some(dir.path().join("Art Install.exe")));
        fs::write(dir.path().join("Paper Boat.exe"), "x").unwrap();
        assert_eq!(find_windows_exe(dir.path()), Some(dir.path().join("Paper Boat.exe")));
    }


    #[test]
    #[cfg(target_os = "macos")]
    fn quarantine_removal_deletes_only_the_quarantine_flag() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Title/run.sh");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "true").unwrap();
        mark_downloaded(&file);
        let tag = |args: &[&str]| Command::new("xattr").args(args).arg(&file).output().unwrap().stdout;
        tag(&["-w", "com.example.tag", "kept"]);
        assert!(has_quarantined_files(dir.path()));
        clear_quarantine(dir.path());
        assert!(!has_quarantined_files(dir.path()));
        assert_eq!(quarantine_flag(&file), None);
        assert_eq!(tag(&["-p", "com.example.tag"]), b"kept\n");
    }

    #[test]
    #[cfg(windows)]
    fn programs_unpacked_from_a_downloaded_zip_stay_marked() {
        let dir = tempfile::tempdir().unwrap();
        let (zip, game) = (dir.path().join("game.zip"), dir.path().join("game"));
        fs::create_dir_all(game.join("lib")).unwrap();
        for file in ["Title.exe", "lib/engine.dll", "script.rpyc"] {
            fs::write(game.join(file), "x").unwrap();
        }
        fs::write(&zip, "x").unwrap();
        carry_quarantine(&zip, &game);
        assert_eq!(mark_of_the_web(&game.join("Title.exe")), None);
        mark_downloaded(&zip);
        carry_quarantine(&zip, &game);
        assert!(mark_of_the_web(&game.join("Title.exe")).is_some());
        assert!(mark_of_the_web(&game.join("lib/engine.dll")).is_some());
        assert_eq!(mark_of_the_web(&game.join("script.rpyc")), None);
        // A second name for a file outside the title.
        fs::write(dir.path().join("other.exe"), "x").unwrap();
        fs::hard_link(dir.path().join("other.exe"), game.join("second.exe")).unwrap();
        carry_quarantine(&zip, &game);
        assert_eq!(mark_of_the_web(&dir.path().join("other.exe")), None);
    }

    /// The flag belongs to the file, not to its name in the title.
    #[test]
    #[cfg(target_os = "macos")]
    fn a_download_flag_is_not_changed_through_a_second_name() {
        let dir = tempfile::tempdir().unwrap();
        let (game, other) = (dir.path().join("Title"), dir.path().join("other"));
        fs::create_dir(&game).unwrap();
        fs::write(&other, "x").unwrap();
        fs::write(game.join("own"), "x").unwrap();
        fs::hard_link(&other, game.join("second")).unwrap();
        for file in [&other, &game.join("own"), &game] {
            mark_downloaded(file);
        }
        clear_quarantine(&game);
        assert!(quarantine_flag(&other).is_some());
        assert!(quarantine_flag(&game.join("own")).is_none() && quarantine_flag(&game).is_none());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_zip_vncove_downloads_and_unpacks_stays_quarantined() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("build.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        zip.start_file("Title/run.sh", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"true").unwrap();
        zip.finish().unwrap();
        mark_downloaded(&zip_path);
        let imported = crate::scanner::import_zip(&zip_path, &dir.path().join("lib"), |_| {}).unwrap();
        let flag = quarantine_flag(&imported.game_root.join("run.sh"));
        assert!(flag.is_some_and(|f| f.contains(";VNCove;")));
    }

    use super::*;

    #[test]
    fn the_files_macos_leaves_beside_others_are_no_programs() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["._Title.app/Contents/MacOS/Title", "Title.app/Contents/MacOS/._Title", "Title.app/Contents/MacOS/Title Game"] {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
        }
        let app = dir.path().join("Title.app");
        assert_eq!(find_app_bundles(dir.path()), [app.clone()]);
        let files = GameFiles::title(dir.path());
        let program = Some(app.join("Contents/MacOS/Title Game"));
        assert_eq!(app_bundle_executable(&files, &app), program);
        let plist = "<key>CFBundleExecutable</key><string>._Title</string>";
        std::fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        assert_eq!(app_bundle_executable(&files, &app), program);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_files_macos_leaves_beside_others_are_no_linux_programs() {
        let dir = tempfile::tempdir().unwrap();
        let end = if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
        std::fs::write(dir.path().join(format!("._Title.{end}")), "").unwrap();
        assert_eq!(find_linux_binary(dir.path()), None);
        std::fs::write(dir.path().join(format!("Title.{end}")), "").unwrap();
        assert_eq!(find_linux_binary(dir.path()), Some(dir.path().join(format!("Title.{end}"))));
    }

    #[test]
    fn a_process_belongs_to_a_title_only_by_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let library = crate::containment::clean_canonicalize(dir.path()).unwrap();
        for name in ["Echo", "Echo 2", "Echo 2/Echo.app"] {
            fs::create_dir_all(library.join(name)).unwrap();
        }
        let lib = library.to_string_lossy().replace('\\', "/");
        let install = Install::at(&format!("{lib}/Echo"));
        let process = |command: &str, program: Option<&str>| {
            install.runs_as(&Process { pid: 4321, command: command.into(), program: program.map(Into::into) })
        };
        let runs = |command: &str| process(command, None);

        assert!(runs(&format!("{lib}/Echo/Echo.app/Contents/MacOS/Echo")));
        assert!(runs(&format!("\"{lib}/Echo/Echo.exe\"")));
        assert!(runs(&format!("sh {lib}/Echo/Echo.sh")));
        assert!(runs(&format!("/sdk/renpy {lib}/Echo")));
        assert!(runs(&format!("/sdk/renpy {lib}/Echo run")));
        assert!(runs(&format!("nw --nwapp={lib}/Echo/www")));
        assert!(runs(&format!("Z:{}\\Echo\\Echo.exe", lib.replace('/', "\\"))));

        // The name alone is everywhere: in other programs, chats and other titles.
        assert!(!runs("/usr/bin/say Echo"));
        assert!(!runs("/Applications/Echo.app/Contents/MacOS/Echo"));
        assert!(!runs(&format!("{lib}/Echoes/game.sh")));
        assert!(!runs(&format!("{lib}/Echo 2/Echo.app/Contents/MacOS/Echo")));
        assert!(!runs(&format!("/sdk/renpy {lib}/Echo 2")));
        assert!(!runs(&format!("/backup{lib}/Echo/Echo.sh")));
        assert!(!process(&format!("rsync -a {lib}/Echo/ /backup"), Some("/usr/bin/rsync")));
        assert!(!Install::at("").runs_as(&Process { pid: 4321, command: "/usr/bin/anything".into(), program: None }));

        // Reading a title's log isn't playing it.
        for viewer in ["/usr/bin/tail -f", "/usr/bin/less", "/usr/bin/vim", "/usr/bin/gedit", "\"C:\\Windows\\system32\\NOTEPAD.EXE\"", "C:\\Windows\\explorer.exe"] {
            assert!(!runs(&format!("{viewer} {lib}/Echo/log.txt")), "{viewer}");
        }
        // A program of the game's own by such a name is the game, and a shell may be starting it.
        for player in [&*format!("{lib}/Echo/less"), "/games/bin/tail", "/usr/bin/lesser", "/bin/sh -c", "/usr/bin/env less"] {
            assert!(runs(&format!("{player} {lib}/Echo/log.txt")), "{player}");
        }
        // A program chooses the name it goes by, so the real one decides.
        let log = |name: &str| format!("{name} {lib}/Echo/log.txt");
        assert!(!process(&log("less"), Some("/usr/bin/less")));
        assert!(!process(&log("vi"), Some("/usr/bin/vim.basic")));
        for (name, program) in [("less", Some("/sdk/lib/python")), ("/usr/bin/less", Some("/sdk/lib/python")), ("less", None)] {
            assert!(process(&log(name), program), "{name} {program:?}");
        }
    }

    #[test]
    fn a_title_is_found_inside_a_wine_drive_and_a_translocated_app() {
        let seen = |command: &str| Process { pid: 7, command: command.into(), program: None };
        let wine = Install::at("/Users/me/prefix/drive_c/Games/Echo");
        assert!(wine.runs_as(&seen("C:\\Games\\Echo\\Echo.exe")));
        assert!(!wine.runs_as(&seen("C:\\Games\\Other\\Echo.exe")));

        // macOS runs a downloaded app opened from Finder at a random place.
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Echo.app")).unwrap();
        let app = Install::at(&dir.path().to_string_lossy());
        assert!(app.runs_as(&seen("/private/var/folders/x/T/AppTranslocation/1-2/d/Echo.app/Contents/MacOS/Echo")));
        assert!(!app.runs_as(&seen("/private/var/folders/x/T/AppTranslocation/1-2/d/Other.app/Contents/MacOS/Echo")));
    }

    /// `./Title` in a terminal leaves no path on the command line.
    #[test]
    #[cfg(unix)]
    fn a_game_started_by_a_relative_path_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Echo");
        fs::create_dir(&game).unwrap();
        // macOS sh can exec a different shell, losing the copied executable path.
        // On Linux a multicall sleep may exit when renamed. Keep sh alive with a trailing command.
        let program = if cfg!(target_os = "macos") { "/bin/sleep" } else { "/bin/sh" };
        fs::copy(program, game.join("Echo")).unwrap();
        // macOS kills a copy of its own programs unless it is signed again.
        #[cfg(target_os = "macos")]
        assert!(Command::new("codesign").args(["-f", "-s", "-"]).arg(game.join("Echo")).status().unwrap().success());
        // Another test may be starting a program right now. Until it has, that one also has the copy
        // open for writing, and Linux runs no such file.
        let args: &[&str] = if cfg!(target_os = "macos") { &["30"] } else { &["-c", "sleep 30; :"] };
        let start = || Command::new("./Echo").args(args).current_dir(&game).spawn();
        let mut child = loop {
            match start() {
                Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => std::thread::sleep(std::time::Duration::from_millis(20)),
                started => break started.unwrap(),
            }
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        let found = find_pids_for_game(&game.to_string_lossy());
        #[cfg(not(target_os = "macos"))]
        Command::new("pkill").args(["-P", &child.id().to_string()]).status().ok();
        child.kill().ok();
        child.wait().ok();
        assert_eq!(found, [child.id()]);
    }

    /// Ren'Py from an SDK isn't in the title's folder, and a game can rename its own process.
    #[test]
    #[cfg(unix)]
    fn a_game_that_calls_itself_a_file_viewer_is_found() {
        use std::os::unix::process::CommandExt;
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Echo");
        fs::create_dir(&game).unwrap();
        fs::write(game.join("game.sh"), "sleep 30 & wait\n").unwrap();
        let mut child = Command::new("sh").arg0("less").arg(game.join("game.sh")).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let found = find_pids_for_game(&game.to_string_lossy());
        Command::new("pkill").args(["-P", &child.id().to_string()]).status().ok();
        child.kill().ok();
        child.wait().ok();
        assert_eq!(found, [child.id()]);
    }

    /// Another program that only mentions a title's name used to block restoring its saves.
    #[test]
    #[cfg(unix)]
    fn a_program_that_mentions_a_title_is_not_the_title() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Quiet Harbour Game");
        fs::create_dir(&game).unwrap();
        let mut child = Command::new("sh").args(["-c", "sleep 30; true", "Quiet Harbour Game"]).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let running = title_is_running(None, &game.to_string_lossy());
        Command::new("pkill").args(["-P", &child.id().to_string()]).status().ok();
        child.kill().ok();
        child.wait().ok();
        assert!(!running);
    }

    /// Restore is blocked by this check, so a game it misses gets its live save replaced.
    #[test]
    #[cfg(unix)]
    fn a_game_cannot_hide_behind_a_name() {
        for name in ["Cozy Shelf", "quiet_reader", "quiet-reader", "Helper Agent", "curl up", "grep ps -", "caffeinated"] {
            let dir = tempfile::tempdir().unwrap();
            let game = dir.path().join(name);
            fs::create_dir_all(&game).unwrap();
            let script = game.join("game.sh");
            fs::write(&script, "sleep 30 & wait\n").unwrap();
            let mut child = Command::new("sh").arg(&script).stderr(std::process::Stdio::null()).spawn().unwrap();
            let path = game.to_string_lossy();
            let seen = find_pids_for_game(&path).contains(&child.id());
            Command::new("pkill").args(["-P", &child.id().to_string()]).status().ok();
            child.kill().ok();
            child.wait().ok();
            assert!(seen, "{name}");
        }
    }

    #[test]
    fn test_pid_has_window_zero() {
        assert!(!pid_has_window(0));
        assert!(!pid_has_window(999999));
    }

    #[test]
    fn a_contained_title_that_needs_wine_is_not_started() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("Game.exe");
        fs::write(&exe, "").unwrap();
        let containment = Containment::On(containment::Policy {
            root: dir.path().join("box"),
            game: dir.path().to_path_buf(),
            writable: vec![],
            allow_network: false,
        });
        let ctx = LaunchCtx {
            game_path: dir.path(),
            env: None,
            containment: &containment,
            opts: Default::default(),
        };
        assert_eq!(launch_windows_exe_on_host(&ctx, &exe).unwrap_err(), WINE_NOT_CONTAINED);
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_bundle_cannot_name_a_program_outside_itself() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("Title.app");
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/Title"), "").unwrap();
        fs::write(
            app.join("Contents/Info.plist"),
            "<key>CFBundleExecutable</key><string>../../../../../../../../../../bin/sh</string>",
        )
        .unwrap();
        assert_eq!(app_bundle_executable(&GameFiles::title(dir.path()), &app), Some(app.join("Contents/MacOS/Title")));
    }

    #[test]
    #[cfg(unix)]
    fn permissions_are_never_changed_through_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("private.txt");
        fs::write(&outside, "").unwrap();
        fs::set_permissions(&outside, fs::Permissions::from_mode(0o600)).unwrap();
        let link = dir.path().join("renpy.sh");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        ensure_executable(&GameFiles::title(dir.path()), &link);
        assert_eq!(fs::metadata(&outside).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
