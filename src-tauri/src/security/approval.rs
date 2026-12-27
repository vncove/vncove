//! Asks the reader before a title is opened for the first time, and again when its files change.
//!
//! An approval is a list of the title's files with their SHA-256 hashes, kept in VNCove's data
//! folder, where a contained game can't write and no import ever unpacks. It says that the
//! reader chose to open exactly these files. It never says that they are safe.
//!
//! The download marks of macOS and Windows only add to the prompt. They can't replace it: Linux
//! has none, unpacking tools drop them, and a crafted folder can carry a false one.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;

use super::files::{name_of, Files};
use crate::db::Game;
use crate::game_files::GameFiles;
use crate::{cores, private_copy, title_lock};

/// Error `launch_game` returns when the reader has to approve the title first.
pub const NEEDS_APPROVAL: &str = "NEEDS_APPROVAL";

/// What the prompt tells the reader about a title.
#[derive(Debug, Clone, Serialize)]
pub struct LaunchApproval {
    /// Names exactly the files described here. `launch_game` accepts it only while they are
    /// still the same.
    pub token: String,
    /// The reader approved this title before, and its files have changed since.
    pub changed: bool,
    /// The system marked files here as downloaded from the internet.
    pub downloaded: bool,
    /// How much space the private copy can take that opening this title makes. Nothing if it needs
    /// none, or has one already.
    pub copy_bytes: Option<u64>,
    /// Things VNCove's own scan noticed, in plain words. Finding nothing proves nothing.
    /// One of each kind first.
    pub findings: Vec<String>,
    /// How many there are in all, which can be more.
    pub findings_count: usize,
}

/// What the reader was last shown for each title, until they answer.
static SHOWN: Mutex<Option<HashMap<String, Files>>> = Mutex::new(None);

pub struct Title {
    id: String,
    engine: String,
    folder: PathBuf,
    /// Save folders inside the title.
    saves: Vec<PathBuf>,
    /// Folders with the game's own scripts.
    scripts: Vec<PathBuf>,
    /// Where the title keeps files that its story changes, if it does.
    story: Option<PathBuf>,
    copy_bytes: Option<u64>,
    app_data: PathBuf,
    record: PathBuf,
}

impl Title {
    pub fn new(game: &Game, app_data: &Path) -> Self {
        let folder = crate::game_files::title_folder(Path::new(&game.path));
        let core = cores::get_by_str(&game.engine);
        let mut saves = core.writable_dirs(&folder);
        saves.retain(|dir| *dir != folder);
        let copy = private_copy::info(game, app_data);
        Self {
            id: game.id.clone(),
            engine: game.engine.clone(),
            story: private_copy::is_needed(game, &folder, app_data).then(|| core.project_root(&folder).ok()).flatten(),
            copy_bytes: copy.filter(|copy| copy.path.is_none()).map(|copy| copy.bytes),
            scripts: core.script_folders(&folder),
            folder,
            saves,
            app_data: app_data.to_path_buf(),
            record: record_path(app_data, &game.id),
        }
    }

    /// Whether the reader has approved the files as they are now.
    pub fn is_approved(&self) -> Result<bool, String> {
        match self.approved() {
            Some(approved) => Ok(self.files()? == approved),
            None => Ok(false),
        }
    }

    /// Look the title over for the prompt.
    pub fn describe(&self) -> Result<LaunchApproval, String> {
        let approved = self.approved();
        let files = self.files()?;
        let token = files.token();
        let mut shown = SHOWN.lock().map_err(|e| e.to_string())?;
        shown.get_or_insert_with(HashMap::new).insert(self.id.clone(), files);
        drop(shown);
        let report = super::audit_game_folder(&self.folder, Some(&self.engine));
        Ok(LaunchApproval {
            token,
            changed: approved.is_some(),
            downloaded: is_downloaded(&self.folder),
            copy_bytes: self.copy_bytes,
            findings: report.anomalies.iter().map(super::SecurityAnomaly::line).collect(),
            findings_count: report.anomaly_count,
        })
    }

    /// Record the reader's yes to what `token` names. False if the files have changed since.
    pub fn approve(&self, token: &str) -> Result<bool, String> {
        let shown = SHOWN.lock().map_err(|e| e.to_string())?.as_mut().and_then(|all| all.remove(&self.id));
        let Some(shown) = shown.filter(|files| files.token() == token) else { return Ok(false) };
        if self.files()? != shown {
            return Ok(false);
        }
        self.save(&shown)?;
        Ok(true)
    }

    /// Whether the title may open now: it is approved, or `answer` is the reader's yes to it.
    /// `prepare` adds VNCove's own files.
    pub fn may_open(&self, answer: Option<&str>, prepare: impl FnOnce()) -> Result<bool, String> {
        let approved = match answer {
            Some(token) => self.approve(token),
            None => self.is_approved(),
        }?;
        if approved {
            self.change(true, prepare);
        }
        Ok(approved)
    }

    /// Make a change of VNCove's own, such as adding fonts, without asking again. A title that
    /// wasn't approved before stays that way, and so does one that is open: what it changes
    /// meanwhile would be approved along with it.
    pub fn edit<T>(&self, change: impl FnOnce() -> T) -> T {
        let held = title_lock::hold(&self.app_data, &self.id);
        let is_closed = held.is_ok() && title_lock::require_closed(&self.app_data, &self.id).is_ok();
        self.change(is_closed && self.is_approved().unwrap_or(false), change)
    }

    fn change<T>(&self, was_approved: bool, change: impl FnOnce() -> T) -> T {
        let (result, is_different) = crate::installs::edit(&self.app_data, &self.id, &self.folder, change);
        if was_approved && is_different {
            let _ = self.files().and_then(|files| self.save(&files));
        }
        result
    }

    fn approved(&self) -> Option<Files> {
        serde_json::from_slice(&self.records().read(&self.record).ok()?).ok()
    }

    fn save(&self, files: &Files) -> Result<(), String> {
        let text = serde_json::to_vec(files).map_err(|e| e.to_string())?;
        let folder = self.record.parent().ok_or("no folder for approvals")?;
        let records = self.records();
        records.create_dir_all(folder).and_then(|()| records.write(&self.record, &text)).map_err(|e| e.to_string())
    }

    /// VNCove's own folder of approvals.
    fn records(&self) -> GameFiles {
        self.record.parent().map_or_else(GameFiles::default, |folder| GameFiles::default().and(folder))
    }

    /// Every file that could change what the title does.
    fn files(&self) -> Result<Files, String> {
        let skip = |path: &Path, name: &str, is_program: bool| !is_program && self.may_change(path, name);
        Files::list(&GameFiles::title(&self.folder), &self.folder, skip)
    }

    /// Files that change as the reader plays. Everything else has to stay as it was approved.
    fn may_change(&self, path: &Path, name: &str) -> bool {
        let core = cores::get_by_str(&self.engine);
        let is_story = |root: &PathBuf| path.strip_prefix(root).is_ok_and(|way| private_copy::is_story(core, &name_of(way)));
        crate::saves::is_clutter(name.rsplit('/').next().unwrap_or(name))
            || self.saves.iter().filter_map(|dir| path.strip_prefix(dir).ok()).any(is_plain_save)
            || core.changes_while_playing(name) && !self.scripts.iter().any(|dir| path.starts_with(dir))
            || self.story.as_ref().is_some_and(is_story)
    }
}

fn record_path(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("approvals").join(format!("{game_id}.json"))
}

pub fn forget(app_data: &Path, game_id: &str) {
    let _ = GameFiles::default().and(app_data).remove_file(&record_path(app_data, game_id));
}

/// Whether a file, by its path in a save folder, is plainly a save. Ren'Py runs scripts from
/// anywhere under `game`, and a folder can be a Mac app, so everything else that turns up in a
/// save folder is asked about.
///
/// A save can still carry code: Ren'Py's are Python pickles, and those of RPG Maker XP to VX Ace
/// are Ruby's Marshal data, which their engines run as they load them. They change with every
/// session, so asking about them would teach the reader to always say yes. What limits such a
/// save is the sandbox, not this question.
pub(crate) fn is_plain_save(path: &Path) -> bool {
    const DATA: &[&str] = &[
        "bak", "dat", "jpg", "json", "lsd", "png", "rmmzsave", "rpgsave", "sav", "save", "txt", "webp",
    ];
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else { return false };
    if path.parent().is_some_and(|folder| folder.to_string_lossy().contains('.')) {
        return false;
    }
    let mut name = name.to_ascii_lowercase();
    // A copy that VNCove's sync set aside, or one Ren'Py hasn't finished writing.
    for mark in [".conflict_local_", ".conflict_spark_"] {
        if let Some((save, date)) = name.rsplit_once(mark) {
            if !date.is_empty() && date.bytes().all(|b| b.is_ascii_digit()) {
                name = save.to_string();
                break;
            }
        }
    }
    let name = name.strip_suffix(".new").unwrap_or(&name);
    name == "persistent" || name.rsplit_once('.').is_some_and(|(stem, kind)| !stem.is_empty() && DATA.contains(&kind))
}

#[cfg(target_os = "macos")]
fn is_downloaded(folder: &Path) -> bool {
    cores::host::has_quarantined_files(folder)
}

/// Windows notes the origin of a download in a stream beside each program.
#[cfg(windows)]
fn is_downloaded(folder: &Path) -> bool {
    GameFiles::title(folder).files(folder).any(|item| cores::host::mark_of_the_web(item.path()).is_some())
}

#[cfg(not(any(target_os = "macos", windows)))]
fn is_downloaded(_folder: &Path) -> bool {
    false
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::super::files::is_program;
    use super::*;
    use std::fs;

    struct Lab {
        #[cfg_attr(windows, allow(dead_code, reason = "keeps the folder"))]
        dir: tempfile::TempDir,
        title: Title,
    }

    impl Lab {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("Title");
            let lab = Self {
                title: Title {
                    id: uuid::Uuid::new_v4().to_string(),
                    engine: "renpy".into(),
                    saves: vec![folder.join("game/saves")],
                    scripts: vec![folder.join("game")],
                    story: None,
                    copy_bytes: None,
                    app_data: dir.path().join("data"),
                    record: record_path(&dir.path().join("data"), "title"),
                    folder,
                },
                dir,
            };
            lab.put("game/script.rpyc", "story");
            lab.put("game/saves/1-1.save", "save");
            lab
        }

        fn put(&self, file: &str, text: &str) {
            let path = self.title.folder.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }

        fn approve(&self) {
            assert!(self.title.approve(&self.title.describe().unwrap().token).unwrap());
        }

        fn approved(&self) -> bool {
            self.title.is_approved().unwrap()
        }
    }

    #[test]
    fn a_title_is_asked_about_once() {
        let lab = Lab::new();
        assert!(!lab.approved());
        assert!(!lab.title.describe().unwrap().changed);
        lab.approve();
        assert!(lab.approved());
        assert!(lab.approved());
    }

    #[test]
    fn any_changed_added_or_removed_file_asks_again() {
        for (file, text) in [("game/script.rpyc", "other"), ("game/new.rpyc", "x"), ("game/saves/evil.rpyc", "x")] {
            let lab = Lab::new();
            lab.approve();
            lab.put(file, text);
            assert!(!lab.approved(), "{file}");
            assert!(lab.title.describe().unwrap().changed);
        }
        let lab = Lab::new();
        lab.approve();
        fs::remove_file(lab.title.folder.join("game/script.rpyc")).unwrap();
        assert!(!lab.approved());
    }

    #[test]
    fn a_change_that_keeps_size_and_date_is_noticed() {
        let lab = Lab::new();
        lab.approve();
        let script = lab.title.folder.join("game/script.rpyc");
        let date = fs::metadata(&script).unwrap().modified().unwrap();
        fs::remove_file(&script).unwrap();
        fs::write(&script, "STORY").unwrap();
        fs::File::options().write(true).open(&script).unwrap().set_modified(date).unwrap();
        assert!(!lab.approved());
    }

    /// Write to a file through memory, which some systems don't note in the file's times.
    #[cfg(unix)]
    struct Mapped(*mut libc::c_void, usize);

    #[cfg(unix)]
    impl Mapped {
        fn new(path: &Path) -> Self {
            let file = fs::File::options().read(true).write(true).open(path).unwrap();
            let size = file.metadata().unwrap().len() as usize;
            let (access, fd) = (libc::PROT_READ | libc::PROT_WRITE, std::os::fd::AsRawFd::as_raw_fd(&file));
            // SAFETY: a new mapping of a file that is open.
            let at = unsafe { libc::mmap(std::ptr::null_mut(), size, access, libc::MAP_SHARED, fd, 0) };
            assert!(at != libc::MAP_FAILED);
            Self(at, size)
        }

        fn write(&self, text: &str) {
            assert_eq!(text.len(), self.1);
            // SAFETY: the mapping is exactly this long.
            unsafe { std::ptr::copy_nonoverlapping(text.as_ptr(), self.0.cast(), self.1) };
        }
    }

    /// A contained title can write to its own folder with some engines, and can undo every sign of
    /// that but the contents.
    #[test]
    #[cfg(unix)]
    fn a_change_that_leaves_all_times_as_they_were_is_noticed() {
        let lab = Lab::new();
        let script = Mapped::new(&lab.title.folder.join("game/script.rpyc"));
        script.write("Story");
        std::thread::sleep(std::time::Duration::from_millis(2100));
        lab.approve();
        assert!(lab.approved());
        script.write("STORY");
        assert!(!lab.approved());
    }

    #[test]
    fn saves_and_moving_the_same_files_do_not_ask_again() {
        let lab = Lab::new();
        lab.approve();
        lab.put("game/saves/1-1.save", "later");
        lab.put("game/saves/2-1.save", "new");
        lab.put(".DS_Store", "finder");
        let script = lab.title.folder.join("game/script.rpyc");
        fs::remove_file(&script).unwrap();
        fs::write(&script, "story").unwrap();
        assert!(lab.approved());
    }

    /// A save folder is the one place a contained game can write, so only files that are plainly
    /// saves may turn up there unseen.
    #[test]
    fn only_plain_saves_may_change_in_a_save_folder() {
        for plain in [
            "1-1-LT1.save", "persistent", "persistent.new", "auto-1-LT1.save.new", "file1.rpgsave", "file1.rmmzsave",
            "navigation.json", "1-1-LT1.save.conflict_spark_1766000000", "sync/2-1-LT1.save",
        ] {
            let lab = Lab::new();
            lab.approve();
            lab.put(&format!("game/saves/{plain}"), "x");
            assert!(lab.approved(), "{plain}");
        }
        for other in [
            "Launcher", "run.ps1", "a.vbs", "a.desktop", "a.so.1", "a.appimage", "a.lnk", "a.pck", "a.html", "a.xp3",
            "Title.app/Contents/MacOS/1.save", "Title.app/persistent", "1.save.exe", "a.rpy", "x.conflict_local_1",
        ] {
            let lab = Lab::new();
            lab.approve();
            lab.put(&format!("game/saves/{other}"), "x");
            assert!(!lab.approved(), "{other}");
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_file_the_system_may_run_asks_whatever_its_name() {
        use std::os::unix::fs::PermissionsExt;
        for file in ["game/saves/2-1.save", "game/saves/persistent", "game/saves/notes.txt", "log.txt", ".DS_Store"] {
            let lab = Lab::new();
            lab.approve();
            lab.put(file, "x");
            assert!(lab.approved(), "{file}");
            fs::set_permissions(lab.title.folder.join(file), fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!lab.approved(), "{file}");
        }
    }

    /// `cargo test --lib exfat -- --ignored`
    #[test]
    #[ignore = "attaches a disk image"]
    #[cfg(target_os = "macos")]
    fn an_exfat_drive_does_not_make_every_save_ask() {
        let dir = tempfile::tempdir().unwrap();
        let (image, drive) = (dir.path().join("drive.dmg"), dir.path().join("drive"));
        let hdiutil = |args: &[&str], path: &Path| {
            assert!(std::process::Command::new("hdiutil").args(args).arg(path).output().unwrap().status.success());
        };
        hdiutil(&["create", "-size", "4m", "-fs", "ExFAT", "-volname", "VNCOVE"], &image);
        hdiutil(&["attach", "-nobrowse", "-mountpoint", drive.to_str().unwrap()], &image);
        let save = drive.join("1-1.save");
        fs::write(&save, "x").unwrap();
        let meta = fs::metadata(&save).unwrap();
        let (mode, asks) = (std::os::unix::fs::PermissionsExt::mode(&meta.permissions()), is_program(&save, &meta));
        hdiutil(&["detach", "-force"], &drive);
        assert!(mode & 0o111 != 0 && !asks, "{mode:o}");
    }

    #[test]
    #[cfg(windows)]
    fn a_program_from_the_internet_is_noticed_in_any_folder() {
        for file in ["Title.exe", "bin/x64/Title.exe"] {
            let lab = Lab::new();
            lab.put(file, "x");
            assert!(!lab.title.describe().unwrap().downloaded);
            cores::host::mark_downloaded(&lab.title.folder.join(file));
            assert!(lab.title.describe().unwrap().downloaded, "{file}");
        }
    }

    /// `VNCOVE_NOTARIZED_APP=/Applications/Some.app cargo test --lib notarized -- --ignored`
    #[test]
    #[ignore = "needs an app that Apple has notarized"]
    #[cfg(target_os = "macos")]
    fn a_notarized_app_vouches_for_nothing_beside_it() {
        let app = std::env::var("VNCOVE_NOTARIZED_APP").expect("VNCOVE_NOTARIZED_APP");
        let lab = Lab::new();
        let copy = lab.title.folder.join("Title.app");
        assert!(std::process::Command::new("ditto").arg(app).arg(&copy).status().unwrap().success());
        let check = std::process::Command::new("spctl").args(["-a", "-vv"]).arg(&copy).output().unwrap();
        assert!(String::from_utf8_lossy(&check.stderr).contains("Notarized"), "Apple hasn’t notarized it");
        assert!(!lab.title.may_open(None, || ()).unwrap(), "it was opened without a question");
        lab.approve();
        lab.put("start.sh", "#!/bin/sh");
        assert!(!lab.approved(), "the script beside it was accepted");
    }

    #[test]
    #[cfg(unix)]
    fn a_link_in_a_save_folder_is_never_a_plain_save() {
        let lab = Lab::new();
        lab.approve();
        std::os::unix::fs::symlink("/etc/hosts", lab.title.folder.join("game/saves/2-1.save")).unwrap();
        assert!(!lab.approved());
    }

    /// Engines that save next to the game: its known save files may change, everything else asks.
    #[test]
    fn a_title_that_saves_beside_itself_asks_about_everything_but_its_saves() {
        for (engine, save) in [("rpgmaker", "Save01.rvdata2"), ("rpgmaker", "Save1.lsd"), ("tyrano", "title_sf.sav")] {
            for (file, asks) in [(save, false), ("Game.dll", true), ("notes.dat", true), ("Data/Save01.rvdata2", true)] {
                let dir = tempfile::tempdir().unwrap();
                let folder = dir.path().join("Title");
                let game: Game = serde_json::from_value(serde_json::json!({
                    "id": uuid::Uuid::new_v4().to_string(), "title": "Title", "path": folder, "engine": engine, "sandboxed": true,
                    "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
                }))
                .unwrap();
                fs::create_dir_all(folder.join("Data")).unwrap();
                fs::write(folder.join("Game.ini"), "x").unwrap();
                let title = Title::new(&game, &dir.path().join("data"));
                assert!(title.approve(&title.describe().unwrap().token).unwrap());
                fs::write(folder.join(file), "x").unwrap();
                assert_eq!(title.is_approved().unwrap(), !asks, "{engine}: {file}");
            }
        }
    }

    /// Without its sandbox, the story of such a title changes the installed files.
    #[test]
    fn a_story_that_changes_its_own_files_does_not_ask_again() {
        for (characters, may) in [("characters/ann.chr", true), ("characters/ann.png", false)] {
            let dir = tempfile::tempdir().unwrap();
            let folder = dir.path().join("Title");
            let put = |file: &str, text: &str| {
                fs::create_dir_all(folder.join(file).parent().unwrap()).unwrap();
                fs::write(folder.join(file), text).unwrap();
            };
            put("game/scripts.rpa", "story");
            put(characters, "x");
            put("game/firstrun", "");
            let game: Game = serde_json::from_value(serde_json::json!({
                "id": uuid::Uuid::new_v4().to_string(), "title": "Title", "path": folder, "engine": "renpy", "sandboxed": false,
                "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
            }))
            .unwrap();
            let title = Title::new(&game, &dir.path().join("data"));
            assert!(title.approve(&title.describe().unwrap().token).unwrap());
            put("game/firstrun", "1");
            assert_eq!(title.is_approved().unwrap(), may, "{characters}");
            put("game/new.rpy", "x");
            assert!(!title.is_approved().unwrap());
        }
    }

    /// Ren'Py writes these on every start when it may.
    #[test]
    fn ren_py_s_own_logs_do_not_ask_again() {
        let lab = Lab::new();
        lab.approve();
        for log in ["log.txt", "traceback.txt", "errors.txt"] {
            lab.put(log, "x");
            assert!(lab.approved(), "{log}");
        }
        lab.put("game/log.txt", "x");
        assert!(!lab.approved());
    }

    /// The same name among the game's own files is one of them, whatever that folder is called.
    #[test]
    fn a_log_among_the_games_own_files_asks() {
        for (program, folder, asks) in [("Lantern.py", "Lantern", true), ("x.txt", "data", true), ("Lantern.py", "other", false), ("Lantern.py", "", false)] {
            let dir = tempfile::tempdir().unwrap();
            let title = dir.path().join("Title");
            fs::create_dir_all(title.join(folder)).unwrap();
            fs::write(title.join(program), "x").unwrap();
            fs::create_dir_all(title.join("renpy")).unwrap();
            fs::write(title.join(folder).join("script.rpy"), "x").unwrap();
            let game: Game = serde_json::from_value(serde_json::json!({
                "id": uuid::Uuid::new_v4().to_string(), "title": "Title", "path": title, "engine": "renpy", "sandboxed": true,
                "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
            }))
            .unwrap();
            let approval = Title::new(&game, &dir.path().join("data"));
            assert!(approval.approve(&approval.describe().unwrap().token).unwrap());
            fs::write(title.join(folder).join("log.txt"), "x").unwrap();
            assert_eq!(approval.is_approved().unwrap(), !asks, "{folder}");
        }
    }

    #[test]
    fn the_question_says_how_many_findings_there_are_in_all() {
        let lab = Lab::new();
        for i in 0..250 {
            lab.put(&format!("{i}.bat"), "");
        }
        let question = lab.title.describe().unwrap();
        assert_eq!((question.findings.len(), question.findings_count), (200, 250));
    }

    #[test]
    fn an_answer_counts_only_for_what_was_shown() {
        let lab = Lab::new();
        let shown = lab.title.describe().unwrap().token;
        lab.put("game/script.rpyc", "swapped while the reader was deciding");
        assert!(!lab.title.approve(&shown).unwrap());
        assert!(!lab.title.approve("anything").unwrap());
        assert!(!lab.title.approve(&shown).unwrap(), "an answer is used once");
        assert!(!lab.approved());
    }

    #[test]
    fn a_title_cannot_bring_its_own_approval() {
        let lab = Lab::new();
        let files = lab.title.files().unwrap();
        lab.put("approvals/title.json", &serde_json::to_string(&files).unwrap());
        assert!(!lab.approved());
    }

    #[test]
    fn edits_by_vncove_keep_an_approval_but_never_create_one() {
        let lab = Lab::new();
        lab.title.edit(|| lab.put("game/vncove_font.rpy", "font"));
        assert!(!lab.approved());
        lab.approve();
        lab.title.edit(|| lab.put("game/vncove_font.rpy", "other font"));
        assert!(lab.approved());
        // Something else changed first, so the reader still has to see it.
        lab.put("game/script.rpyc", "swapped");
        lab.title.edit(|| lab.put("game/vncove_font.rpy", "third font"));
        assert!(!lab.approved());
    }

    /// It could change a file of its own meanwhile, which would be approved along with VNCove's.
    #[test]
    fn an_edit_while_the_title_is_open_is_asked_about() {
        let lab = Lab::new();
        lab.approve();
        let open = title_lock::mark_open(&lab.title.app_data, &lab.title.id).unwrap();
        lab.title.edit(|| lab.put("game/vncove_font.rpy", "font"));
        drop(open);
        assert!(!lab.approved());
    }

    #[test]
    fn nothing_is_added_to_a_title_before_the_reader_says_yes() {
        let lab = Lab::new();
        let prepare = || lab.put("game/vncove_tweaks.rpy", "tweaks");
        assert!(!lab.title.may_open(None, prepare).unwrap());
        assert!(!lab.title.may_open(Some("no such answer"), prepare).unwrap());
        assert!(!lab.title.folder.join("game/vncove_tweaks.rpy").exists());
        let answer = lab.title.describe().unwrap().token;
        assert!(lab.title.may_open(Some(&answer), prepare).unwrap());
        assert!(lab.title.folder.join("game/vncove_tweaks.rpy").exists());
        assert!(lab.title.may_open(None, prepare).unwrap());
    }

    #[test]
    #[cfg(unix)]
    fn links_count_by_where_they_lead() {
        let lab = Lab::new();
        let link = lab.title.folder.join("game/link");
        std::os::unix::fs::symlink(lab.dir.path(), &link).unwrap();
        lab.approve();
        assert!(lab.approved());
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("/etc", &link).unwrap();
        assert!(!lab.approved());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_macos_approval_flag_that_came_with_the_files_is_worth_nothing() {
        let lab = Lab::new();
        let flagged = std::process::Command::new("xattr")
            .args(["-wr", "com.apple.quarantine", "00c1;65000000;Safari;"])
            .arg(&lab.title.folder)
            .status()
            .unwrap();
        assert!(flagged.success());
        assert!(!lab.approved());
        assert!(lab.title.describe().unwrap().downloaded);
    }
}
