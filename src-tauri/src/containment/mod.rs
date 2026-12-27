//! Runs a game so that it can only reach what it needs.
//!
//! A contained title gets its own home folder, may read (not change) its game folder, and is cut
//! off from the reader's files, other titles, VNCove's data, other programs and, unless allowed,
//! the network. The rules come from the operating system: Seatbelt on macOS, namespaces and
//! seccomp through Bubblewrap on Linux, and an AppContainer inside a job object on Windows.
//!
//! A contained launch goes through [`supervisor`], a second copy of VNCove that applies the rules,
//! reports whether they took effect, and stops whatever the game leaves running. If any of that
//! fails the game is not started. See `docs/THREAT_MODEL.md` for what is and isn't protected.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "linux", all(unix, test)))]
mod pulse;
#[cfg(windows)]
mod speaker;
pub mod status;
pub mod supervisor;
#[cfg(windows)]
mod windows;

/// How VNCove's program ends when a contained game starts it.
pub const REFUSED: i32 = 77;

/// A game can start VNCove's own program inside its sandbox. There it may read text aloud on
/// Windows, and is nothing else, whatever its arguments and environment say. Call first thing in
/// `main`; it returns only outside a sandbox.
pub fn refuse_inside() {
    #[cfg(target_os = "macos")]
    let inside = macos::is_inside();
    #[cfg(target_os = "linux")]
    let inside = linux::is_inside();
    #[cfg(windows)]
    let inside = windows::is_inside();
    if !inside {
        return;
    }
    #[cfg(windows)]
    if let Some(code) = speaker::run_if_requested() {
        std::process::exit(code);
    }
    eprintln!("VNCove doesn’t run inside a game’s sandbox.");
    std::process::exit(REFUSED);
}

/// Whether a launch is contained. There is no default: every caller has to decide.
#[derive(Clone, Debug)]
pub enum Containment {
    /// The reader turned the sandbox off for this title.
    Off,
    On(Policy),
}

/// What a contained title may touch.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Policy {
    /// The title's own folder under VNCove's `sandboxes`: home, temp and settings. Read-write.
    pub root: PathBuf,
    /// The game's folder. Read-only, apart from `writable`.
    pub game: PathBuf,
    /// Folders inside `game` where this engine keeps saves, or all of it for a private copy.
    pub writable: Vec<PathBuf>,
    pub allow_network: bool,
}

/// One program to start under a [`Policy`].
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Job {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub env: HashMap<String, String>,
    pub policy: Policy,
    /// A Ren'Py SDK outside the game's folder. Read-only.
    pub runtime: Option<PathBuf>,
}

/// Folders of the reader's home that hold many unrelated things. A title kept directly in one,
/// rather than in a folder of its own, can't be contained: its "own folder" would be all of it.
const SHARED_HOME_FOLDERS: &[&str] = &[
    "Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures", "Videos", "Public",
    "Library", "Library/Application Support", "Applications", "Games", "AppData", "AppData/Local", "AppData/LocalLow",
    "AppData/Roaming", ".cache", ".config", ".local", ".local/share", ".ssh",
];

/// The same for the system's own folders.
#[cfg(unix)]
const SHARED_FOLDERS: &[&str] = &[
    "/private/etc", "/private/tmp", "/private/var", "/private/var/tmp", "/run/media", "/usr/bin", "/usr/lib",
    "/usr/local", "/usr/share", "/var/tmp",
];
#[cfg(windows)]
const SHARED_FOLDERS: &[&str] = &["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "ProgramData", "PUBLIC"];

/// VNCove's folders for things that each have a folder of their own.
const OWN_FOLDERS: &[&str] = &["library", "renpy_sdks"];

impl Job {
    /// Resolve every path and refuse a job whose rules would be too wide or make no sense.
    pub(crate) fn check(mut self, home: Option<&Path>) -> Result<Self, String> {
        let real = |path: &Path| {
            clean_canonicalize(path).map_err(|e| format!("Couldn’t find {}: {e}", path.display()))
        };
        self.policy.root = real(&self.policy.root)?;
        self.policy.game = real(&self.policy.game)?;
        self.runtime = self.runtime.as_deref().map(real).transpose()?;
        self.cwd = real(&self.cwd)?;
        self.program = real(&self.program)?;
        #[cfg(windows)]
        for path in [&self.program, &self.cwd, &self.policy.game] {
            check_length(path)?;
        }
        let home = home.and_then(|h| real(h).ok());
        let owner = crate::title_lock::of_sandbox(&self.policy.root);
        let owner = owner.as_ref().map(|(data, id)| (&**data, Some(*id)));
        for folder in std::iter::once(&self.policy.game).chain(&self.runtime) {
            if self.policy.root.starts_with(folder) || is_shared_folder(home.as_deref(), owner, folder) {
                return Err(loose(folder));
            }
        }
        let inside = |path: &Path| {
            path.starts_with(&self.policy.game)
                || self.runtime.as_deref().is_some_and(|r| path.starts_with(r))
        };
        if !inside(&self.program) || !inside(&self.cwd) {
            return Err("This title’s launcher is a link to something outside its folder, so it wasn’t started.".into());
        }
        // A save folder that is a link elsewhere must not become a hole.
        let game = self.policy.game.clone();
        self.policy.writable = std::mem::take(&mut self.policy.writable)
            .into_iter()
            .filter_map(|dir| clean_canonicalize(&dir).ok())
            .filter(|dir| dir.starts_with(&game) && crate::game_files::chosen::is_dir(dir))
            .collect();
        Ok(self)
    }
}

/// Windows starts no program, and changes no permissions, by a longer path than this.
#[cfg(any(windows, test))]
fn check_length(path: &Path) -> Result<(), String> {
    const MAX_PATH: usize = 260;
    // One is taken by the end, and a folder needs room for a separator.
    if path.to_string_lossy().encode_utf16().count() < MAX_PATH - 1 {
        return Ok(());
    }
    Err(format!(
        "The path of this title is longer than the {MAX_PATH} characters Windows allows: “{}”. Give the folders inside the title shorter names, or move it to a folder with a shorter path and relink it.",
        path.display()
    ))
}

fn loose(folder: &Path) -> String {
    format!(
        "This title can’t be sandboxed because its files are loose in “{}”, together with other things. Move the game into a folder of its own and relink it.",
        folder.display()
    )
}

/// True for folders that hold more than one title: a whole drive, home itself and anything above
/// it, folders like Downloads, the system's own, and VNCove's data. That comes with the ID of the
/// title that is opened, whose private copy is the only one it may use.
fn is_shared_folder(home: Option<&Path>, data: Option<(&Path, Option<&str>)>, folder: &Path) -> bool {
    let is = |other: &Path| clean_canonicalize(other).is_ok_and(|other| other == folder);
    is_system_folder(folder)
        || is(&std::env::temp_dir())
        || home.is_some_and(|home| {
            home.starts_with(folder) || SHARED_HOME_FOLDERS.iter().any(|name| home.join(name) == folder)
        })
        || data.is_some_and(|(data, id)| {
            let own = || OWN_FOLDERS.iter().any(|name| folder.parent().is_some_and(|p| p.starts_with(data.join(name))));
            // The folder in `copies/<title>/files` is all of it that a game may touch.
            let is_copy = || {
                let way = folder.strip_prefix(data.join("copies")).map(|way| way.components().collect::<Vec<_>>());
                way.is_ok_and(|way| way.len() == 3 && id.is_some_and(|id| way[0].as_os_str() == id) && way[1].as_os_str() == "files")
            };
            data.starts_with(folder) || (folder.starts_with(data) && !own() && !is_copy())
        })
}

#[cfg(unix)]
fn is_system_folder(folder: &Path) -> bool {
    let Some(parent) = folder.parent().and_then(Path::to_str) else { return true };
    let is_drive = match parent {
        "/" | "/Volumes" | "/mnt" | "/media" | "/run/media" => true,
        // Where Linux puts drives, by the name of the person who plugged them in.
        _ => matches!(parent.rsplit_once('/'), Some(("/media" | "/run/media", _))),
    };
    is_drive || folder.starts_with("/System") || SHARED_FOLDERS.iter().any(|shared| Path::new(shared) == folder)
}

#[cfg(windows)]
fn is_system_folder(folder: &Path) -> bool {
    let named = |name: &str| clean_canonicalize(Path::new(&std::env::var_os(name)?)).ok();
    let is_public = |dir: &Path| named("PUBLIC").is_some_and(|public| public == dir);
    folder.parent().is_none_or(is_public)
        || named("SystemRoot").is_some_and(|windows| folder.starts_with(windows))
        || SHARED_FOLDERS.iter().filter_map(|name| named(name)).any(|shared| shared == folder)
        || named("PUBLIC").is_some_and(|public| public.parent() == Some(folder))
}

/// Refuse a title whose folder also holds the reader's library, and so other titles.
pub fn check_apart(folder: &Path, library: Option<&Path>) -> Result<(), String> {
    let real = |path: &Path| clean_canonicalize(path).ok();
    match (real(folder), library.and_then(real)) {
        (Some(folder), Some(library)) if library.starts_with(&folder) => Err(loose(&folder)),
        _ => Ok(()),
    }
}

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Whether a title in this folder could be contained, for telling the reader before a launch.
pub(crate) fn check_folder(folder: &Path, data: &Path, library: Option<&Path>) -> Result<(), String> {
    check_apart(folder, library)?;
    let folder = clean_canonicalize(folder).map_err(|_| "This title’s folder is missing.".to_string())?;
    let home = home().and_then(|h| clean_canonicalize(&h).ok());
    let data = clean_canonicalize(data).ok();
    if is_shared_folder(home.as_deref(), data.as_deref().map(|data| (data, None)), &folder) { Err(loose(&folder)) } else { Ok(()) }
}

/// Whether this system can contain anything at all.
fn check_system(folder: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    linux::check()?;
    #[cfg(windows)]
    windows::check(folder)?;
    let _ = folder;
    Ok(())
}

/// `canonicalize` without the `\\?\` prefix Windows adds, which many games can't open.
#[allow(clippy::disallowed_methods, reason = "finds where the folders of a launch really are; the job is then checked against them")]
pub(crate) fn clean_canonicalize(path: &Path) -> std::io::Result<PathBuf> {
    let real = path.canonicalize()?;
    #[cfg(windows)]
    if let Some(text) = real.to_str() {
        if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
            return Ok(PathBuf::from(format!(r"\\{rest}")));
        }
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return Ok(PathBuf::from(rest));
        }
    }
    Ok(real)
}

/// Start a contained program. Returns the game's process ID once its rules are in force.
pub(crate) fn start(job: Job) -> Result<u32, String> {
    supervisor::start(&job.check(home().as_deref())?)
}

/// Remove what the system keeps about a title's sandbox besides its folder.
#[cfg(windows)]
pub(crate) fn forget(root: &Path) {
    windows::forget(root);
}

/// Variables a game needs from the reader's session. Nothing else is passed on, since the
/// environment often holds tokens and the addresses of private services.
#[cfg(target_os = "macos")]
const SESSION_ENV: &[&str] = &["LANG", "LC_ALL", "LC_CTYPE", "TZ", "USER", "LOGNAME"];
#[cfg(target_os = "linux")]
const SESSION_ENV: &[&str] = &[
    "LANG", "LANGUAGE", "LC_ALL", "LC_CTYPE", "TZ", "USER", "LOGNAME", "XDG_SESSION_TYPE",
    "XDG_CURRENT_DESKTOP", "XCURSOR_THEME", "XCURSOR_SIZE", "LIBGL_ALWAYS_SOFTWARE",
];
#[cfg(windows)]
const SESSION_ENV: &[&str] = &[
    "SystemRoot", "windir", "SystemDrive", "ComSpec", "PATHEXT", "ProgramData", "ALLUSERSPROFILE",
    "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles",
    "CommonProgramFiles(x86)", "CommonProgramW6432", "PUBLIC", "OS", "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE", "PROCESSOR_ARCHITEW6432", "PROCESSOR_IDENTIFIER", "PROCESSOR_LEVEL",
    "PROCESSOR_REVISION", "USERNAME", "COMPUTERNAME", "LANG",
];

/// The complete environment for a contained program.
fn job_env(job: &Job) -> HashMap<String, String> {
    let mut env: HashMap<String, String> = SESSION_ENV
        .iter()
        .filter_map(|key| Some((key.to_string(), std::env::var(key).ok()?)))
        .collect();
    let path = if cfg!(windows) {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        format!(r"{root}\system32;{root};{root}\System32\Wbem")
    } else {
        "/usr/bin:/bin:/usr/sbin:/sbin".into()
    };
    env.insert("PATH".into(), path);
    env.extend(job.env.clone());
    env
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Folders {
        _dir: tempfile::TempDir,
        home: PathBuf,
    }

    fn folders() -> Folders {
        let dir = tempfile::tempdir().unwrap();
        let home = clean_canonicalize(dir.path()).unwrap().join("home");
        for sub in ["box", "Games/Title/game/saves", "Downloads", "Documents"] {
            fs::create_dir_all(home.join(sub)).unwrap();
        }
        fs::write(home.join("Games/Title/run.sh"), "").unwrap();
        fs::write(home.join("Downloads/run.sh"), "").unwrap();
        Folders { _dir: dir, home }
    }

    fn job(home: &Path, game: &str) -> Job {
        let game = home.join(game);
        Job {
            program: game.join("run.sh"),
            args: vec![],
            cwd: game.clone(),
            env: HashMap::new(),
            policy: Policy {
                root: home.join("box"),
                writable: vec![game.join("game/saves")],
                game,
                allow_network: false,
            },
            runtime: None,
        }
    }

    #[test]
    fn a_title_in_its_own_folder_can_be_contained() {
        let f = folders();
        let job = job(&f.home, "Games/Title").check(Some(&f.home)).unwrap();
        assert_eq!(job.policy.writable, [clean_canonicalize(&f.home.join("Games/Title/game/saves")).unwrap()]);
    }

    #[test]
    fn a_title_loose_in_a_shared_folder_is_refused() {
        let f = folders();
        fs::write(f.home.join("run.sh"), "").unwrap();
        for game in ["Downloads", "."] {
            let error = job(&f.home, game).check(Some(&f.home)).unwrap_err();
            assert!(error.contains("folder of its own"), "{game}: {error}");
        }
    }

    #[test]
    fn a_path_that_is_too_long_for_windows_is_explained() {
        let path = |length: usize| PathBuf::from(format!("C:\\{}", "é".repeat(length - 3)));
        assert_eq!(check_length(&path(258)), Ok(()));
        for length in [259, 260, 400] {
            let why = check_length(&path(length)).unwrap_err();
            assert!(why.contains("longer than the 260 characters"), "{why}");
        }
    }

    /// A title's folder may be read as a whole, so it must hold nothing but the title.
    #[test]
    fn folders_that_hold_other_things_are_refused() {
        let f = folders();
        let data = f.home.join("Data");
        for sub in ["sandboxes/one", "sandboxes/two/home", "library/Title", "backups/x", "approvals", "renpy_sdks/sdk", "My Library/Title", "copies/one/files/game", "copies/two/files/game"] {
            fs::create_dir_all(data.join(sub)).unwrap();
        }
        let shared = |folder: &Path| is_shared_folder(Some(&f.home), Some((&data, Some("one"))), &clean_canonicalize(folder).unwrap());
        for sub in ["", "sandboxes", "sandboxes/one", "sandboxes/two/home", "library", "backups/x", "approvals", "renpy_sdks", "My Library", "copies", "copies/one", "copies/one/files", "copies/two/files/game"] {
            assert!(shared(&data.join(sub)), "{sub}");
        }
        for sub in ["library/Title", "renpy_sdks/sdk", "copies/one/files/game"] {
            assert!(!shared(&data.join(sub)), "{sub}");
        }
        assert!(shared(&std::env::temp_dir()));
        #[cfg(target_os = "macos")]
        let system = ["/tmp", "/Applications", "/Users", "/Library", "/usr/local", "/opt", "/Volumes/Macintosh HD"];
        #[cfg(target_os = "linux")]
        let system = ["/tmp", "/usr", "/usr/local", "/opt", "/var", "/etc", "/home"];
        #[cfg(windows)]
        let system = [r"C:\", r"C:\Users", r"C:\Users\Public", r"C:\Program Files", r"C:\Windows", r"C:\Windows\System32"];
        for folder in system.map(Path::new).into_iter().filter(|p| p.exists()) {
            assert!(shared(folder), "{}", folder.display());
        }
    }

    #[test]
    fn a_folder_that_holds_the_library_is_refused() {
        let f = folders();
        let library = f.home.join("Games");
        for (folder, ok) in [("Games", false), (".", false), ("Games/Title", true), ("Documents", true)] {
            assert_eq!(check_apart(&f.home.join(folder), Some(&library)).is_ok(), ok, "{folder}");
        }
    }

    #[test]
    fn a_runtime_that_holds_the_sandbox_is_refused() {
        let f = folders();
        let mut job = job(&f.home, "Games/Title");
        job.runtime = Some(f.home.clone());
        assert!(job.check(None).is_err());
    }

    #[test]
    #[cfg(unix)]
    fn links_out_of_the_game_folder_are_not_followed() {
        let f = folders();
        let game = f.home.join("Games/Title");
        fs::remove_dir(game.join("game/saves")).unwrap();
        std::os::unix::fs::symlink(f.home.join("Documents"), game.join("game/saves")).unwrap();
        let checked = job(&f.home, "Games/Title").check(Some(&f.home)).unwrap();
        assert!(checked.policy.writable.is_empty(), "{:?}", checked.policy.writable);

        fs::remove_file(game.join("run.sh")).unwrap();
        std::os::unix::fs::symlink(f.home.join("Downloads/run.sh"), game.join("run.sh")).unwrap();
        assert!(job(&f.home, "Games/Title").check(Some(&f.home)).is_err());
    }

    #[test]
    fn only_listed_variables_are_passed_on() {
        let f = folders();
        std::env::set_var("VNCOVE_UNIT_TEST_TOKEN", "secret");
        let mut job = job(&f.home, "Games/Title");
        job.env.insert("HOME".into(), "/box".into());
        let env = job_env(&job);
        assert!(!env.contains_key("VNCOVE_UNIT_TEST_TOKEN"));
        assert!(!env.contains_key("SSH_AUTH_SOCK"));
        assert_eq!(env["HOME"], "/box");
    }
}
