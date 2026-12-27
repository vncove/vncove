//! Every engine and save layout, through everything that moves saves: no save may get lost on the
//! way, and Continue has to open the one the reader chose last.
use super::*;
use std::collections::BTreeSet;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

enum At {
    /// In the engine's own folder in the reader's home, or in the sandbox.
    Home,
    /// In this folder of the title.
    Title(&'static str),
}
use At::{Home, Title};

struct Layout {
    name: &'static str,
    engine: &'static str,
    /// What the title's folder is called, before and after an update.
    folders: [&'static str; 2],
    /// Files that make up a build. One that ends in `/` is an empty folder.
    build: &'static [(&'static str, &'static str)],
    at: At,
    slots: [&'static str; 2],
}

const PLAIN: [&str; 2] = ["Title-1.0", "Title-1.1"];
const APP: [&str; 2] = ["Title-1.0.app", "Title-1.1.app"];
const SAVES: [&str; 2] = ["1-1-LT1.save", "2-1-LT1.save"];
const OPTIONS: &str = "define config.save_directory = \"NAME\"\n";

#[rustfmt::skip]
const LAYOUTS: &[Layout] = &[
    Layout { name: "renpy", engine: "renpy", folders: PLAIN, build: &[("game/options.rpy", OPTIONS), ("game/script.rpy", "")], at: Home, slots: SAVES },
    Layout { name: "renpy, unnamed", engine: "renpy", folders: ["Title", "Title"], build: &[("game/script.rpy", "")], at: Home, slots: SAVES },
    Layout { name: "renpy beside the game", engine: "renpy", folders: PLAIN, build: &[("game/options.rpy", OPTIONS), ("game/script.rpy", "")], at: Title("game/saves"), slots: SAVES },
    Layout { name: "renpy one folder down", engine: "renpy", folders: PLAIN, build: &[("Title-pc/game/options.rpy", OPTIONS), ("Title-pc/game/script.rpy", ""), ("renpy.sh", "")], at: Title("Title-pc/game/saves"), slots: SAVES },
    Layout { name: "renpy mac app", engine: "renpy", folders: APP, build: &[("Contents/Resources/autorun/game/options.rpy", OPTIONS), ("Contents/Resources/autorun/game/script.rpy", "")], at: Home, slots: SAVES },
    Layout { name: "renpy in a mac app", engine: "renpy", folders: APP, build: &[("Contents/Resources/autorun/game/script.rpy", "")], at: Title("Contents/Resources/autorun/game/saves"), slots: SAVES },
    Layout { name: "renpy in an app in a folder", engine: "renpy", folders: PLAIN, build: &[("Title.app/Contents/Resources/autorun/game/script.rpy", "")], at: Title("Title.app/Contents/Resources/autorun/game/saves"), slots: SAVES },
    Layout { name: "renpy in an app's resources", engine: "renpy", folders: APP, build: &[("Contents/Resources/game/script.rpy", "")], at: Title("Contents/Resources/game/saves"), slots: SAVES },
    Layout { name: "renpy behind an empty folder", engine: "renpy", folders: APP, build: &[("Contents/Resources/autorun/game/script.rpy", ""), ("game/saves/", "")], at: Title("Contents/Resources/autorun/game/saves"), slots: SAVES },
    Layout { name: "godot", engine: "godot", folders: PLAIN, build: &[("project.godot", "config/name=\"NAME\"\n")], at: Home, slots: ["slot1.save", "slot2.sav"] },
    Layout { name: "godot profiles", engine: "godot", folders: PLAIN, build: &[("project.godot", "config/name=\"NAME\"\n")], at: Home, slots: ["profile1/save1.dat", "profile2/save1.dat"] },
    Layout { name: "godot beside the game", engine: "godot", folders: PLAIN, build: &[("Title.pck", "")], at: Title("user"), slots: ["a/save.json", "b/save.json"] },
    Layout { name: "unity", engine: "unity", folders: PLAIN, build: &[("Title_Data/app.info", "Studio\nNAME\n")], at: Home, slots: ["save1.es3", "slot.dat"] },
    Layout { name: "unity profiles", engine: "unity", folders: PLAIN, build: &[("Title_Data/app.info", "Studio\nNAME\n")], at: Home, slots: ["profile1/a/save1.dat", "profile1/b/save1.dat"] },
    Layout { name: "unity beside the game", engine: "unity", folders: PLAIN, build: &[("Title_Data/app.info", "Studio\nNAME\n")], at: Title("SaveData"), slots: ["p1/save1.dat", "save1.dat"] },
    Layout { name: "rpg maker mv", engine: "rpgmaker", folders: PLAIN, build: &[("www/js/rpg_core.js", "")], at: Title("www/save"), slots: ["file1.rpgsave", "file2.rpgsave"] },
    Layout { name: "rpg maker mv, saves outside www", engine: "rpgmaker", folders: PLAIN, build: &[("www/js/rpg_core.js", "")], at: Title("save"), slots: ["file1.rpgsave", "file2.rpgsave"] },
    Layout { name: "rpg maker mz", engine: "rpgmaker", folders: PLAIN, build: &[("js/rmmz_core.js", "")], at: Title("save"), slots: ["file1.rmmzsave", "file2.rmmzsave"] },
    Layout { name: "rpg maker mac app", engine: "rpgmaker", folders: APP, build: &[("Contents/Resources/app.nw/js/rmmz_core.js", "")], at: Title("Contents/Resources/app.nw/save"), slots: ["file1.rmmzsave", "file2.rmmzsave"] },
    Layout { name: "rpg maker xp", engine: "rpgmaker", folders: PLAIN, build: &[("Game.ini", ""), ("Data/Scripts.rxdata", "")], at: Title(""), slots: ["Save1.rxdata", "Save2.rxdata"] },
    Layout { name: "rpg maker vx", engine: "rpgmaker", folders: PLAIN, build: &[("Game.ini", ""), ("Data/Scripts.rvdata", "")], at: Title(""), slots: ["Save1.rvdata", "Save2.rvdata"] },
    Layout { name: "rpg maker vx ace", engine: "rpgmaker", folders: PLAIN, build: &[("Game.ini", ""), ("Data/Scripts.rvdata2", "")], at: Title(""), slots: ["Save01.rvdata2", "Save02.rvdata2"] },
    Layout { name: "rpg maker 2003", engine: "rpgmaker", folders: PLAIN, build: &[("RPG_RT.ini", ""), ("RPG_RT.ldb", "")], at: Title(""), slots: ["Save01.lsd", "Save15.lsd"] },
    Layout { name: "tyrano", engine: "tyrano", folders: PLAIN, build: &[("tyrano/tyrano.js", "")], at: Title(""), slots: ["title_sf.sav", "title_tyrano_data.sav"] },
    Layout { name: "kirikiri", engine: "kirikiri", folders: PLAIN, build: &[("data.xp3", "")], at: Title("savedata"), slots: ["data00.kdt", "data01.kdt"] },
];

fn at(ms: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_790_000_000_000 + ms)
}

struct Journey<'a> {
    layout: &'a Layout,
    ad: PathBuf,
    game: Game,
    /// What each slot holds, as the reader last left it.
    slots: [String; 2],
    case: String,
}

impl Journey<'_> {
    /// Unpack a build, which may bring along a save of its developer's.
    fn install(&self, library: &str, version: usize, shipped: bool) -> PathBuf {
        let folder = self.ad.join(library).join(format!("{version}")).join(self.layout.folders[version]);
        for (file, text) in self.layout.build {
            let path = folder.join(file);
            if file.ends_with('/') {
                fs::create_dir_all(path).unwrap();
            } else {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text.replace("NAME", &self.game.title)).unwrap();
            }
        }
        if let (true, Title(inside)) = (shipped, &self.layout.at) {
            put(&folder.join(inside).join(self.layout.slots[0]), "shipped");
        }
        assert_eq!(crate::scanner::detect_engine(&folder).as_str(), self.layout.engine, "{}", self.case);
        folder
    }

    /// Where the engine keeps this slot now.
    fn slot(&self, slot: usize) -> PathBuf {
        let folder = match self.layout.at {
            Title(inside) => Path::new(&self.game.path).join(inside),
            Home => get_save_dir_for_game(
                Path::new(&self.game.path), &self.game.engine.parse().unwrap(), self.game.sandboxed, Some(&self.ad), &self.game.id,
            ),
        };
        folder.join(self.layout.slots[slot])
    }

    fn play(&mut self, slot: usize, text: &str, ms: u64) {
        let path = self.slot(slot);
        put(&path, text);
        fs::File::options().write(true).open(path).unwrap().set_modified(at(ms)).unwrap();
        self.slots[slot] = text.into();
    }

    fn listed(&self) -> Vec<SaveSlot> {
        crate::cores::get_by_str(&self.game.engine).list_slots(&crate::cores::SaveCtx::of(&self.game, &self.ad))
    }

    /// Nothing is lost, every slot holds what it should, and `latest` is what Continue opens.
    fn check(&self, step: &str, latest: usize) {
        let case = format!("{}: {step}", self.case);
        let read = |path: &String| fs::read_to_string(path).unwrap();
        let live = self.listed();
        for (index, text) in self.slots.iter().enumerate() {
            assert!(live.iter().any(|slot| read(&slot.file_path) == *text), "{case}: {text} isn't listed in {:?}", live.iter().map(|slot| (&slot.slot_name, read(&slot.file_path))).collect::<Vec<_>>());
            if matches!(self.layout.at, Home) {
                assert_eq!(fs::read_to_string(self.slot(index)).ok().as_ref(), Some(text), "{case}: {}", self.slot(index).display());
            }
        }
        assert_eq!(live.first().map(|slot| read(&slot.file_path)), Some(self.slots[latest].clone()), "{case}: Continue");
    }

    /// A save from before VNCove had the title, where it doesn't look for any.
    fn stray(&self, number: usize) -> PathBuf {
        let places = ["Saved Games/Save01.rvdata2", "www/saves/file1.rpgsave", "PlayerData/slot1.sav"];
        Path::new(&self.game.path).join(places[number % places.len()])
    }

    fn update(&mut self, number: usize) {
        let (old, new) = (PathBuf::from(&self.game.path), self.install("library", 1, true));
        history::protect(&self.game, &self.ad, "Before updating title").unwrap();
        let engine = self.game.engine.parse().unwrap();
        carry_install_saves(&old, &new, &engine, &self.ad, &self.game.id).unwrap();
        history::follow_update(&self.game, &Game { path: new.to_string_lossy().into(), ..self.game.clone() }, &self.ad).unwrap();
        let clean = || remove_replaced_install(&old, &new, &engine, Some(&self.ad.join("library")), &self.ad, &self.game.id);
        let stray = self.stray(number);
        let left = clean().unwrap_or_else(|e| panic!("{}: {e}", self.case));
        assert!(!old.exists());
        assert_eq!(left, 1, "{}: {}", self.case, stray.display());
        // It isn't in the new version, but the reader can put it back.
        self.game.path = new.to_string_lossy().into();
        let backups = list_saves(&game_backup_dir(&self.ad, &self.game.id));
        let backup = backups.iter().find(|b| fs::read_to_string(&b.path).unwrap() == "elsewhere").unwrap();
        restore_backup(Path::new(&backup.path), &self.game, &self.ad).unwrap_or_else(|e| panic!("{}: {e}", self.case));
        assert_eq!(fs::read_to_string(self.stray(number)).unwrap(), "elsewhere", "{}", self.case);
    }

    fn switch(&mut self) {
        let on = !self.game.sandboxed;
        if on {
            sandbox::ensure_sandbox_dirs(&self.ad, &self.game.id).unwrap();
        }
        history::protect(&self.game, &self.ad, "Before changing save locations").unwrap();
        migrate_sandbox_toggle(&self.ad, &self.game, on).unwrap();
        self.game.sandboxed = on;
    }

    fn export(&self) -> PathBuf {
        let zip = self.ad.join("progress.zip");
        let places = places(&self.game, &self.ad);
        export_game_progress(&self.ad, &self.game.id, &self.game.title, &self.game.engine, self.game.sandboxed, &places, &zip)
            .unwrap_or_else(|e| panic!("{}: {e}", self.case));
        zip
    }

    fn import(&self, zip: &Path) {
        import_game_progress(&self.ad, &self.game.id, &self.game.title, &self.game.engine, self.game.sandboxed, zip).unwrap();
    }

    fn restore(&mut self, slot: usize, text: &str) {
        let backups = list_saves(&game_backup_dir(&self.ad, &self.game.id));
        let backup = backups.iter().find(|b| fs::read_to_string(&b.path).unwrap() == text);
        let backup = Path::new(&backup.unwrap_or_else(|| panic!("{}: no backup of {text}", self.case)).path);
        match self.game.engine.as_str() {
            "renpy" => history::restore_backup(&self.game, &self.ad, backup),
            _ => restore_game_save(backup, &self.game, &self.ad),
        }
        .unwrap_or_else(|e| panic!("{}: {text}: {e}", self.case));
        self.slots[slot] = text.into();
    }

    /// Everything VNCove could still give back to the reader.
    fn kept(&self) -> BTreeSet<String> {
        let backups = list_saves(&game_backup_dir(&self.ad, &self.game.id)).into_iter().map(|b| b.path);
        let files = backups.chain(self.listed().into_iter().map(|slot| slot.file_path));
        files.map(|path| fs::read_to_string(path).unwrap()).collect()
    }
}

/// The layouts are shared out among this many threads, to save time.
const PARTS: usize = 5;

fn travel_all(ad: &Path, part: usize) {
    let (mut done, mut failed) = (0, 0);
    for (number, layout) in LAYOUTS.iter().enumerate().filter(|(number, _)| number % PARTS == part) {
        done += 1;
        for sandboxed in [false, true] {
            failed += usize::from(std::panic::catch_unwind(|| travel(ad, number, layout, sandboxed)).is_err());
        }
    }
    assert!(done > 0);
    assert_eq!(failed, 0, "journeys that lost something");
}

fn travel(ad: &Path, number: usize, layout: &Layout, sandboxed: bool) {
    let title = format!("Title {number} {sandboxed}");
    // No title finds the saves of the one before it.
    sandbox::tests::HOME.set(tempfile::tempdir().unwrap());
    let ad = ad.join(&title);
    fs::create_dir_all(&ad).unwrap();
    let game = Game { engine: layout.engine.into(), sandboxed, title: title.clone(), ..sample_game(&ad, "title") };
    let case = format!("{}, {}", layout.name, if sandboxed { "sandboxed" } else { "not sandboxed" });
    let mut one = Journey { layout, ad: ad.clone(), game, slots: Default::default(), case };
    one.game.path = one.install("library", 0, false).to_string_lossy().into();
    // Played before VNCove had it.
    one.play(0, "first", 1_000);
    put(&one.stray(number), "elsewhere");
    crate::installs::note_files(&ad, &one.game).unwrap();
    one.play(1, "second", 2_000);
    one.check("play", 1);
    one.update(number);
    one.check("update", 1);
    if matches!(layout.at, Title(_)) {
        assert!(one.kept().contains("shipped"), "{}", one.case);
    }
    one.switch();
    one.check("switch", 1);
    one.play(0, "first, further on", 5_000);
    one.check("play on", 0);
    one.switch();
    one.check("switch back", 0);

    // To another computer, where the title was never played.
    let zip = one.export();
    let other = Game { id: "other".into(), sandboxed: true, ..one.game.clone() };
    let mut two = Journey { layout, ad: ad.clone(), game: other, slots: Default::default(), case: format!("{}, elsewhere", one.case) };
    two.game.path = two.install("other", 1, false).to_string_lossy().into();
    two.import(&zip);
    two.restore(0, "first, further on");
    // Files are dated by a clock that some systems only move every few milliseconds.
    std::thread::sleep(Duration::from_millis(30));
    two.restore(1, "second");
    two.check("restore", 1);
    for slot in [0, 1] {
        assert_eq!(fs::read_to_string(two.slot(slot)).ok().as_ref(), Some(&two.slots[slot]), "{}: {}", two.case, two.slot(slot).display());
    }

    // And back into a title that has moved on.
    one.import(&zip);
    one.play(0, "much further", 9_000);
    one.restore(0, "first, further on");
    one.check("restore over a newer save", 0);
    assert_eq!(fs::read_to_string(one.slot(0)).unwrap(), "first, further on", "{}", one.case);
    assert_eq!(fs::read_to_string(one.slot(1)).unwrap(), "second", "{}", one.case);
    if layout.engine == "renpy" {
        history::run(&one.game, &ad, "undo", 0, None).unwrap();
        one.slots[0] = "much further".into();
        one.check("undo", 0);
    } else {
        assert!(one.kept().contains("much further"), "{}", one.case);
    }
}

#[test]
fn no_step_loses_a_save() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    std::thread::scope(|scope| {
        for part in 0..PARTS {
            let ad = root.join(part.to_string());
            scope.spawn(move || travel_all(&ad, part));
        }
    });
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
