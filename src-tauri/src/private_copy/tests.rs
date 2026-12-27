#![allow(clippy::disallowed_methods, reason = "makes and checks its own files")]
use super::*;
use crate::game_files::cut_short;
use crate::saves;
use std::collections::BTreeMap;
use std::fs;

/// A title that keeps files for its story beside `game`.
struct Lab {
    _dir: tempfile::TempDir,
    ad: PathBuf,
    game: Game,
}

const FILES: &[(&str, &str)] = &[
    ("Title.exe", "program"),
    ("lib/windows-i686/python27.dll", "runtime"),
    ("renpy/bootstrap.pyo", "engine"),
    ("game/scripts.rpa", "story"),
    ("game/firstrun", ""),
    ("game/images/door.png", "closed"),
    ("characters/ann.chr", "ann"),
    ("characters/ben.chr", "ben"),
];

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn tree(folder: &Path) -> BTreeMap<String, String> {
    let files = walkdir::WalkDir::new(folder).into_iter().flatten().filter(|e| !e.file_type().is_dir());
    let name = |path: &Path| path.strip_prefix(folder).unwrap().to_string_lossy().replace('\\', "/");
    files.map(|e| (name(e.path()), fs::read_to_string(e.path()).unwrap_or_else(|_| "?".into()))).collect()
}

fn files(changes: &[(&str, Option<&str>)]) -> BTreeMap<String, String> {
    let mut all: BTreeMap<_, _> = FILES.iter().map(|(name, text)| (name.to_string(), text.to_string())).collect();
    for (name, text) in changes {
        match text {
            Some(text) => drop(all.insert(name.to_string(), text.to_string())),
            None => drop(all.remove(*name)),
        }
    }
    all
}

fn title(path: &Path) -> Game {
    serde_json::from_value(serde_json::json!({
        "id": "g", "title": "Title", "path": path, "engine": "renpy", "sandboxed": true,
        "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
    }))
    .unwrap()
}

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let path = root.join("library/Title-1.0");
        for (name, text) in FILES {
            write(&path.join(name), text);
        }
        Self { ad: root.join("data"), game: title(&path), _dir: dir }
    }

    fn installed(&self) -> PathBuf {
        PathBuf::from(&self.game.path)
    }

    /// Get the copy ready to be opened.
    fn open(&self) -> PathBuf {
        prepare(&self.game, &self.ad).unwrap().expect("this title needs a copy")
    }
}

#[test]
fn the_installed_game_is_left_alone() {
    let lab = Lab::new();
    let copy = lab.open();
    assert!(copy.starts_with(lab.ad.join("copies/g")), "{copy:?}");
    assert_eq!(tree(&copy), files(&[]));
    fs::remove_file(copy.join("characters/ann.chr")).unwrap();
    write(&copy.join("game/firstrun"), "1");
    write(&copy.join("game/scripts.rpa"), "changed");
    lab.open();
    assert_eq!(tree(&lab.installed()), files(&[]));
}

#[test]
fn only_a_sandboxed_title_that_needs_one_gets_a_copy() {
    let mut lab = Lab::new();
    lab.game.sandboxed = false;
    assert_eq!(prepare(&lab.game, &lab.ad), Ok(None));
    lab.game.sandboxed = true;
    lab.game.engine = "unity".into();
    assert_eq!(prepare(&lab.game, &lab.ad), Ok(None));
    lab.game.engine = "renpy".into();
    assert!(prepare(&lab.game, &lab.ad).unwrap().is_some());
    // Without its sandbox, the story may have deleted the last one of the installed characters.
    fs::remove_dir_all(lab.installed().join("characters")).unwrap();
    assert!(prepare(&lab.game, &lab.ad).unwrap().is_some());
    // Pictures of the characters are no reason.
    let lab = Lab::new();
    fs::remove_dir_all(lab.installed().join("characters")).unwrap();
    write(&lab.installed().join("characters/ann.png"), "ann");
    assert_eq!(prepare(&lab.game, &lab.ad), Ok(None));
}

const STORY: &[(&str, Option<&str>)] = &[
    ("characters/ann.chr", None),
    ("characters/ben.chr", Some("BEN")),
    ("characters/new.chr", Some("new")),
    ("game/firstrun", Some("1")),
    ("a note for you.txt", Some("hello")),
    ("a picture.png", Some("picture")),
    ("have a nice weekend!", Some("")),
];

fn play(copy: &Path, changes: &[(&str, Option<&str>)]) {
    for (name, text) in changes {
        match text {
            Some(text) => write(&copy.join(name), text),
            None => fs::remove_file(copy.join(name)).unwrap(),
        }
    }
}

#[test]
fn what_the_story_does_to_its_files_lasts() {
    let lab = Lab::new();
    play(&lab.open(), STORY);
    for _ in 0..2 {
        assert_eq!(tree(&lab.open()), files(STORY));
    }
}

/// Ren'Py runs scripts and archives from anywhere under `game`, `environment.txt` as Python, and
/// Python's own files from more places still.
#[test]
fn nothing_that_can_run_is_ever_different_from_the_installed_game() {
    NOTHING_RUNS.set(true);
    let evil: &[(&str, Option<&str>)] = &[
        ("game/scripts.rpa", Some("evil")),
        ("game/evil.rpy", Some("evil")),
        ("game/evil.rpyc", Some("evil")),
        ("game/saves/evil.rpy", Some("evil")),
        ("game/cache/bytecode.rpyb", Some("evil")),
        ("game/python-packages/evil.txt", Some("evil")),
        ("Title/python-packages/evil.txt", Some("evil")),
        ("launcher/game/python-packages/deep/evil.txt", Some("evil")),
        ("python-packages/evil.txt", Some("evil")),
        ("characters/evil.rpy", Some("evil")),
        ("characters/evil.app/run.txt", Some("evil")),
        ("lib/windows-i686/python27.dll", Some("evil")),
        ("lib/notes.txt", Some("evil")),
        ("renpy/bootstrap.pyo", None),
        ("renpy/evil.txt", Some("evil")),
        ("Title.exe", Some("evil")),
        ("evil.sh", Some("evil")),
        ("environment.txt", Some("evil")),
        ("Environment.TXT", Some("evil")),
        ("game/environment.txt", Some("evil")),
        ("evil.py", Some("evil")),
        (".hidden", Some("evil")),
    ];
    for change in evil {
        let lab = Lab::new();
        let copy = lab.open();
        play(&copy, STORY);
        play(&copy, &[*change]);
        assert_eq!(tree(&lab.open()), files(STORY), "{change:?}");
    }
    // A change that keeps size and date is still seen.
    let lab = Lab::new();
    let script = lab.open().join("game/scripts.rpa");
    let date = fs::metadata(&script).unwrap().modified().unwrap();
    fs::write(&script, "STORY").unwrap();
    fs::File::options().write(true).open(&script).unwrap().set_modified(date).unwrap();
    assert_eq!(tree(&lab.open()), files(&[]));
    // A folder in its place doesn't stop it.
    fs::remove_file(&script).unwrap();
    write(&script.join("inner.rpy"), "evil");
    assert_eq!(tree(&lab.open()), files(&[]));
}

#[test]
#[cfg(unix)]
fn a_link_or_a_program_with_a_harmless_name_does_not_last() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let lab = Lab::new();
    let copy = lab.open();
    let private = lab.ad.join("private.txt");
    write(&private, "private");
    fs::remove_file(copy.join("characters/ann.chr")).unwrap();
    symlink(&private, copy.join("characters/ann.chr")).unwrap();
    symlink(lab.ad.parent().unwrap(), copy.join("characters/all")).unwrap();
    write(&copy.join("characters/tool"), "run me");
    fs::set_permissions(copy.join("characters/tool"), fs::Permissions::from_mode(0o755)).unwrap();
    let after = tree(&lab.open());
    assert!(!after.contains_key("characters/all") && !after.contains_key("characters/tool"), "{after:?}");
    assert!(after.values().all(|text| text != "private"));
    assert_eq!(fs::read_to_string(private).unwrap(), "private");
}

#[test]
#[cfg(unix)]
fn a_program_can_still_run_in_the_copy() {
    use std::os::unix::fs::PermissionsExt;
    let lab = Lab::new();
    let mode = |folder: &Path| fs::metadata(folder.join("Title.exe")).unwrap().permissions().mode() & 0o777;
    fs::set_permissions(lab.installed().join("Title.exe"), fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(mode(&lab.open()), 0o755);
}

/// The new version comes in a folder of its own, and may have another name inside too.
#[test]
fn an_update_brings_its_files_and_keeps_the_story() {
    let mut lab = Lab::new();
    let nested = |version: &str| lab.ad.parent().unwrap().join(format!("library/Nested-{version}"));
    for (version, script) in [("1.0", "story"), ("1.1", "longer story")] {
        for (name, text) in files(&[("game/scripts.rpa", Some(script)), ("characters/cat.chr", Some(version))]) {
            write(&nested(version).join(format!("Title-{version}-pc")).join(name), &text);
        }
    }
    let (old, new) = (nested("1.0"), nested("1.1"));
    write(&old.join("Title-1.0-pc/game/old.rpa"), "gone in 1.1");
    lab.game.path = old.to_string_lossy().into_owned();
    play(&lab.open().join("Title-1.0-pc"), STORY);
    write(&lab.open().join("Title-1.0-pc/game/saves/1-1-LT1.save"), "save");
    lab.game.path = new.to_string_lossy().into_owned();
    let mut wanted = files(STORY);
    wanted.extend([
        ("game/scripts.rpa".into(), "longer story".into()),
        ("characters/cat.chr".into(), "1.1".into()),
        ("game/saves/1-1-LT1.save".into(), "save".into()),
    ]);
    let copy = lab.open();
    assert_eq!(tree(&copy.join("Title-1.1-pc")), wanted);
    assert_eq!(fs::read_dir(&copy).unwrap().count(), 1, "nothing of the old version is left");
    assert_eq!(folder(&lab.ad, "g"), Some(copy));
}

/// VNCove adds fonts, translations and tweaks to the installed game.
#[test]
fn what_vncove_adds_to_the_game_reaches_the_copy() {
    let lab = Lab::new();
    play(&lab.open(), STORY);
    write(&lab.installed().join("game/vncove_fonts.rpy"), "fonts");
    let mut wanted = files(STORY);
    wanted.insert("game/vncove_fonts.rpy".into(), "fonts".into());
    assert_eq!(tree(&lab.open()), wanted);
    fs::remove_file(lab.installed().join("game/vncove_fonts.rpy")).unwrap();
    assert_eq!(tree(&lab.open()), files(STORY));
}

/// Without its sandbox the game changes the installed files, in a story of their own.
#[test]
fn playing_without_the_sandbox_does_not_change_the_story_inside_it() {
    let mut lab = Lab::new();
    let copy = lab.open();
    play(&copy, &[("characters/ann.chr", None)]);
    lab.game.sandboxed = false;
    note_played_outside(&lab.ad, "g").unwrap();
    assert_eq!(prepare(&lab.game, &lab.ad), Ok(None));
    fs::remove_file(lab.installed().join("characters/ben.chr")).unwrap();
    write(&lab.installed().join("game/firstrun"), "1");
    lab.game.sandboxed = true;
    for _ in 0..2 {
        assert_eq!(tree(&lab.open()), files(&[("characters/ann.chr", None)]));
    }
}

#[test]
fn the_copy_can_be_reset() {
    let lab = Lab::new();
    let copy = lab.open();
    play(&copy, STORY);
    write(&copy.join("game/saves/1-1-LT1.save"), "save");
    reset(&lab.game, &lab.ad, false).unwrap();
    assert_eq!(tree(&lab.open()), files(&[("game/saves/1-1-LT1.save", Some("save"))]));
    play(&copy, &STORY[..1]);
    assert_eq!(tree(&lab.open()), files(&[STORY[0], ("game/saves/1-1-LT1.save", Some("save"))]));
}

/// Only story files come back from a story, whatever names are in it.
#[test]
fn a_restored_story_brings_back_nothing_else() {
    let lab = Lab::new();
    lab.open();
    let outside = lab._dir.path().join("outside.txt");
    let bad = ["game/evil.rpy", "game/scripts.rpa", "Title.exe", "../evil.txt", "characters/../../evil.txt", "", "characters/", "characters//evil.txt", "/evil.txt", outside.to_str().unwrap(), "update\\evil.txt", "game\\environment.txt", "environment.txt.", "environment.txt ", "characters/a.txt:evil.rpy"];
    let mut changes: BTreeMap<String, Option<String>> = bad.iter().map(|name| (name.to_string(), Some(BASE64.encode("evil")))).collect();
    changes.insert("renpy/bootstrap.pyo".into(), None);
    changes.insert("characters/ann.chr".into(), None);
    let story = serde_json::to_string(&Story { whole: true, files: changes }).unwrap();
    write(&lab.ad.join("copies/g/story").join(super::STORY), &story);
    assert_eq!(tree(&lab.open()), files(&[("characters/ann.chr", None)]));
    assert!(!tree(lab._dir.path()).values().any(|text| text == "evil"));
}

/// Its files must not change under it, so the reader is told to close it.
#[test]
#[cfg(unix)]
fn a_game_that_is_still_running_keeps_its_copy() {
    let lab = Lab::new();
    let copy = lab.open();
    let mut running = std::process::Command::new("/bin/sh").args(["-c", "sleep 30; :"]).arg(copy.join("Title.sh")).spawn().unwrap();
    // Even with nothing to put right: it could change its files right after they were checked.
    let again = prepare(&lab.game, &lab.ad);
    write(&copy.join("game/scripts.rpa"), "evil");
    let refused = prepare(&lab.game, &lab.ad);
    let kept = fs::read_to_string(copy.join("game/scripts.rpa")).unwrap();
    running.kill().unwrap();
    running.wait().unwrap();
    assert_eq!(again, Err("VNCove couldn’t prepare this game’s private copy. Close the game first.".into()));
    assert_eq!(refused, again);
    assert_eq!(kept, "evil");
    assert_eq!(tree(&lab.open()), files(&[]));
}

thread_local!(
    /// Asking the system for all processes would take most of the time of a test that does it often.
    pub(super) static NOTHING_RUNS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
);

/// Two versions of a title whose folders, inside and out, are named after the version.
fn two_versions(lab: &Lab) -> [PathBuf; 2] {
    [("1.0", "story"), ("1.1", "longer story")].map(|(version, script)| {
        let folder = lab.ad.parent().unwrap().join(format!("library/Nested-{version}"));
        for (name, text) in files(&[("game/scripts.rpa", Some(script)), ("characters/cat.chr", Some(version))]) {
            write(&folder.join(format!("Title-{version}-pc")).join(name), &text);
        }
        folder
    })
}

/// Most programs can't reach files with these names, but a game can make them.
#[test]
#[cfg(windows)]
fn a_file_that_most_programs_can_not_reach_does_not_last() {
    let lab = Lab::new();
    let copy = lab.open();
    play(&copy, STORY);
    // The real name starts with `\\?\`, after which Windows takes every name as it is.
    let real = copy.canonicalize().unwrap();
    let deep = ["a".repeat(120), "b".repeat(120), "evil.rpy".into()].iter().fold(real.join("game"), |at, name| at.join(name));
    for path in [real.join("game").join("evil.rpy."), real.join("aux.rpy"), real.join("characters").join("evil "), deep] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "evil").unwrap();
        lab.open();
        assert_eq!(tree(&real), files(STORY), "{path:?}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Work {
    First,
    Update,
    UpdateInANewFolder,
    UpdateAfterHistoryLooked,
    Restore,
    Repair,
}

/// Stop VNCove after so many changes to files. Says whether that was before it was done.
fn is_cut_short(work: Work, steps: usize) -> bool {
    use Work::*;
    NOTHING_RUNS.set(true);
    let mut lab = Lab::new();
    let [old, new] = two_versions(&lab);
    lab.game.path = old.to_string_lossy().into_owned();
    let mut wanted = files(&[("characters/cat.chr", Some("1.0"))]);
    let mut root = "Title-1.0-pc";
    if work != First {
        let copy = lab.open().join(root);
        play(&copy, STORY);
        write(&copy.join("game/saves/1-1-LT1.save"), "save");
        wanted = files(STORY);
        wanted.extend([("characters/cat.chr".into(), "1.0".into()), ("game/saves/1-1-LT1.save".into(), "save".into())]);
    }
    match work {
        First => {}
        Update => {
            write(&old.join(root).join("game/scripts.rpa"), "longer story");
            wanted.insert("game/scripts.rpa".into(), "longer story".into());
        }
        UpdateInANewFolder | UpdateAfterHistoryLooked => {
            if work == UpdateAfterHistoryLooked {
                note_story(&lab.game, &lab.ad).unwrap();
            }
            lab.game.path = new.to_string_lossy().into_owned();
            root = "Title-1.1-pc";
            wanted.extend([("game/scripts.rpa".into(), "longer story".into()), ("characters/cat.chr".into(), "1.1".into())]);
        }
        Restore => {
            let story = Story { whole: true, files: BTreeMap::from([("characters/ben.chr".into(), None)]) };
            write(&lab.ad.join("copies/g/story").join(super::STORY), &serde_json::to_string(&story).unwrap());
            wanted = files(&[("characters/ben.chr", None), ("characters/cat.chr", Some("1.0")), ("game/saves/1-1-LT1.save", Some("save"))]);
        }
        Repair => write(&folder(&lab.ad, "g").unwrap().join(root).join("game/scripts.rpa"), "evil"),
    }
    let cut_short = cut_short::after(steps, || drop(prepare(&lab.game, &lab.ad)));
    // The next launch, and sometimes the one after it.
    for _ in 0..if steps.is_multiple_of(4) { 2 } else { 1 } {
        let copy = lab.open();
        assert_eq!(tree(&copy.join(root)), wanted, "{work:?}, after step {steps}");
        assert_eq!(fs::read_dir(&copy).unwrap().count(), 1, "{work:?}, after step {steps}");
    }
    let left: Vec<_> = ["new", "old"].iter().filter(|part| lab.ad.join("copies/g").join(part).exists()).collect();
    assert!(left.is_empty(), "{work:?}, after step {steps}: {left:?}");
    cut_short
}

/// VNCove can be stopped at any step, and so can the drive.
fn loses_nothing_when_cut_short(work: Work) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| while is_cut_short(work, next.fetch_add(1, std::sync::atomic::Ordering::SeqCst)) {});
        }
    });
    assert!(next.into_inner() > 5, "{work:?} was never cut short");
}

#[test]
fn a_first_copy_that_is_cut_short_loses_nothing() {
    loses_nothing_when_cut_short(Work::First);
}

#[test]
fn an_update_that_is_cut_short_loses_nothing() {
    loses_nothing_when_cut_short(Work::Update);
}

#[test]
fn an_update_in_a_new_folder_that_is_cut_short_loses_nothing() {
    loses_nothing_when_cut_short(Work::UpdateInANewFolder);
}

#[test]
fn an_update_that_is_cut_short_after_history_looked_loses_nothing() {
    loses_nothing_when_cut_short(Work::UpdateAfterHistoryLooked);
}

#[test]
fn a_restore_that_is_cut_short_loses_nothing() {
    loses_nothing_when_cut_short(Work::Restore);
}

#[test]
fn a_repair_that_is_cut_short_loses_nothing() {
    loses_nothing_when_cut_short(Work::Repair);
}

/// VNCove's own notes can be damaged by a failing drive, or be gone.
#[test]
fn a_copy_without_its_notes_keeps_the_story() {
    let lab = Lab::new();
    play(&lab.open(), STORY);
    let files_of = lab.ad.join("copies/g/files");
    write(&lab.installed().join("game/scripts.rpa"), "longer story");
    let mut wanted = files(STORY);
    wanted.insert("game/scripts.rpa".into(), "longer story".into());
    fs::write(files_of.join("made.json"), "{").unwrap();
    assert_eq!(tree(&lab.open()), wanted);
    fs::remove_file(files_of.join("made.json")).unwrap();
    assert_eq!(tree(&lab.open()), wanted);
    // Without the copy, it comes from what VNCove noted for History.
    note_story(&lab.game, &lab.ad).unwrap();
    fs::remove_dir_all(files_of).unwrap();
    assert_eq!(tree(&lab.open()), wanted);
}

/// Names that aren't text can't be repeated as text, but the game finds the files all the same.
#[test]
#[cfg(any(target_os = "linux", windows))]
fn a_file_with_a_name_that_is_not_text_does_not_last() {
    #[cfg(unix)]
    let odd = |rest: &str| -> std::ffi::OsString {
        std::os::unix::ffi::OsStringExt::from_vec([b"\xff", rest.as_bytes()].concat())
    };
    #[cfg(windows)]
    let odd = |rest: &str| -> std::ffi::OsString {
        std::os::windows::ffi::OsStringExt::from_wide(&[0xD800].into_iter().chain(rest.encode_utf16()).collect::<Vec<_>>())
    };
    let lab = Lab::new();
    // The installed game may have such a file too.
    fs::write(lab.installed().join("game").join(odd("own.rpa")), "own").unwrap();
    let copy = lab.open();
    let installed = tree(&lab.installed());
    assert_eq!((tree(&copy), installed.len()), (installed.clone(), FILES.len() + 1));
    for (folder, name) in [("game", "evil.rpy"), ("", "evil.rpe.py"), ("characters", "ann.chr"), ("game", "own.rpa")] {
        fs::write(copy.join(folder).join(odd(name)), "evil").unwrap();
        // What the name looks like as text, with the contents of another file.
        fs::write(copy.join(folder).join("xffevil.rpy"), "own").unwrap();
        lab.open();
        let after = tree(&copy);
        assert!(!after.values().any(|text| text == "evil"), "{folder}/{name}: {after:?}");
        assert_eq!(after, installed, "{folder}/{name}");
    }
}

/// A game can lock itself and VNCove out of what it made.
#[test]
#[cfg(unix)]
fn a_folder_that_the_game_closed_does_not_stop_the_next_launch() {
    use std::os::unix::fs::PermissionsExt;
    for mode in [0o000, 0o555] {
        let lab = Lab::new();
        let copy = lab.open();
        play(&copy, STORY);
        write(&copy.join("game/more/evil.rpy"), "evil");
        for closed in ["game/more/evil.rpy", "game/more", "characters", "a note for you.txt"] {
            // A file that can run is no story file.
            let mode = if copy.join(closed).is_file() { mode & 0o444 } else { mode };
            fs::set_permissions(copy.join(closed), fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(target_os = "macos")]
        for command in [
            "/bin/chmod +a 'everyone deny delete,delete_child,readsecurity' characters",
            "/usr/bin/chflags uchg 'a picture.png' game/scripts.rpa game",
        ] {
            assert!(std::process::Command::new("/bin/sh").args(["-c", command]).current_dir(&copy).status().unwrap().success());
        }
        assert_eq!(tree(&lab.open()), files(STORY), "{mode:o}");
        // The story goes on, and the title can be removed.
        #[cfg(target_os = "macos")]
        assert!(std::process::Command::new("/usr/bin/chflags").arg("uchg").arg(copy.join("game")).status().unwrap().success());
        remove(&lab.ad, "g");
        assert!(!lab.ad.join("copies/g").exists());
    }
}

/// Nothing that the reader is told is kept may be missing from History.
#[test]
fn a_reset_can_be_undone_or_says_that_it_can_not() {
    NOTHING_RUNS.set(true);
    let story_after = |lab: &Lab| {
        let listed = serde_json::to_value(saves::history::run(&lab.game, &lab.ad, "list", 0, None).unwrap()).unwrap();
        let moment = listed["moments"].as_array().unwrap().iter().find(|m| m["reason"] == "Before resetting the game’s files").cloned();
        let moment = moment.expect("no moment from before the reset");
        assert_eq!(moment["progress"], true);
        saves::history::run(&lab.game, &lab.ad, "progress", moment["id"].as_i64().unwrap(), None).unwrap();
        tree(&lab.open())
    };
    // Without any saves yet, and with progress that is only made after the reset.
    for progress_after in [false, true] {
        let lab = Lab::new();
        play(&lab.open(), STORY);
        reset(&lab.game, &lab.ad, false).unwrap();
        assert_eq!(tree(&lab.open()), files(&[]));
        if progress_after {
            let dir = saves::get_save_dir_for_game(&lab.installed(), &crate::engine::Engine::RenPy, true, Some(&lab.ad), "g");
            write(&dir.join("persistent"), "later");
        }
        assert_eq!(story_after(&lab), files(STORY));
    }
    // Without VNCove's own note about the copy.
    let lab = Lab::new();
    play(&lab.open(), STORY);
    fs::write(lab.ad.join("copies/g/files/made.json"), "{").unwrap();
    reset(&lab.game, &lab.ad, false).unwrap();
    assert_eq!(story_after(&lab), files(STORY));
    // After an update that the copy doesn't have yet.
    let mut lab = Lab::new();
    let [old, new] = two_versions(&lab);
    lab.game.path = old.to_string_lossy().into_owned();
    play(&lab.open().join("Title-1.0-pc"), STORY);
    lab.game.path = new.to_string_lossy().into_owned();
    reset(&lab.game, &lab.ad, false).unwrap();
    let after = story_after(&lab);
    assert!(STORY.iter().all(|(name, text)| after.get(&format!("Title-1.1-pc/{name}")).map(String::as_str) == *text), "{after:?}");
    // More than History keeps.
    let lab = Lab::new();
    let copy = lab.open();
    fs::File::create(copy.join("characters/large.chr")).unwrap().set_len(MOST_STORY + 1).unwrap();
    assert_eq!(reset(&lab.game, &lab.ad, false), Err(TOO_MUCH_TO_KEEP.into()));
    lab.open();
    assert!(copy.join("characters/large.chr").exists());
    reset(&lab.game, &lab.ad, true).unwrap();
    assert_eq!(tree(&lab.open()), files(&[]));
}

/// Until the first launch after an update, the copy is still that of the version before.
#[test]
fn history_notes_the_story_of_a_copy_from_before_an_update() {
    let mut lab = Lab::new();
    let [old, new] = two_versions(&lab);
    lab.game.path = old.to_string_lossy().into_owned();
    play(&lab.open().join("Title-1.0-pc"), STORY);
    lab.game.path = new.to_string_lossy().into_owned();
    note_story(&lab.game, &lab.ad).unwrap();
    let noted: Story = serde_json::from_slice(&fs::read(lab.ad.join("copies/g/story").join(super::STORY)).unwrap()).unwrap();
    assert_eq!(noted.files.len(), STORY.len());
    assert_eq!(info(&lab.game, &lab.ad).unwrap().path, folder(&lab.ad, "g").map(|copy| copy.join("Title-1.0-pc").to_string_lossy().into_owned()));
}

#[test]
fn a_title_that_is_open_is_not_opened_or_reset() {
    let lab = Lab::new();
    lab.open();
    let open = title_lock::mark_open(&lab.ad, "g").unwrap();
    assert!(prepare(&lab.game, &lab.ad).unwrap_err().contains("Close the game first"));
    assert!(reset(&lab.game, &lab.ad, true).unwrap_err().contains("Close the game first"));
    drop(open);
    lab.open();
}

#[test]
fn a_title_whose_folder_is_gone_says_so_and_keeps_its_story() {
    let lab = Lab::new();
    play(&lab.open(), STORY);
    let away = lab.installed().with_file_name("Moved");
    fs::rename(lab.installed(), &away).unwrap();
    for anyway in [false, true] {
        assert_eq!(reset(&lab.game, &lab.ad, anyway), Err(FOLDER_MISSING.into()));
    }
    fs::rename(away, lab.installed()).unwrap();
    assert_eq!(tree(&lab.open()), files(STORY));
}

#[test]
fn history_takes_the_story_back_together_with_progress() {
    let lab = Lab::new();
    let persistent = |text: &str| {
        let dir = saves::get_save_dir_for_game(&lab.installed(), &crate::engine::Engine::RenPy, true, Some(&lab.ad), "g");
        write(&dir.join("persistent"), text);
        dir.join("persistent")
    };
    persistent("start");
    saves::history::protect(&lab.game, &lab.ad, "Before you played").unwrap();
    let copy = lab.open();
    play(&copy, STORY);
    let file = persistent("later");
    saves::history::protect(&lab.game, &lab.ad, "After you played").unwrap();

    saves::history::run(&lab.game, &lab.ad, "progress", 1, None).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "start");
    // Looking at History, or a copy made meanwhile, doesn't undo the restore.
    saves::history::run(&lab.game, &lab.ad, "list", 0, None).unwrap();
    saves::history::protect(&lab.game, &lab.ad, "Before you played").unwrap();
    assert_eq!(tree(&lab.open()), files(&[]));

    saves::history::run(&lab.game, &lab.ad, "undo", 0, None).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "later");
    assert_eq!(tree(&lab.open()), files(STORY));
}

#[test]
fn saves_in_the_copy_are_the_titles_saves() {
    let lab = Lab::new();
    let copy = lab.open();
    write(&copy.join("game/saves/1-1-LT1.save"), "save");
    let places = saves::places(&lab.game, &lab.ad);
    let dir = copy.join("game/saves");
    assert!(places.dirs.contains(&dir), "{:?}", places.dirs);
    assert_eq!(places.files.read(&dir.join("1-1-LT1.save")).unwrap(), b"save");
    assert!(!places.dirs[0].starts_with(&copy), "the main folder stays the sandbox's");
}

#[test]
fn removing_a_title_removes_its_copy() {
    let lab = Lab::new();
    lab.open();
    remove(&lab.ad, "g");
    assert!(!lab.ad.join("copies/g").exists());
    assert_eq!(tree(&lab.installed()), files(&[]));
}
