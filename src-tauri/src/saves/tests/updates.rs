//! An update deletes the old copy of a title only when nothing in it would be lost.
use super::*;

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|_| "missing".into())
}

struct Update {
    _temp: tempfile::TempDir,
    ad: PathBuf,
    game: Game,
    old: PathBuf,
    new: PathBuf,
}

/// A title as VNCove installed it, and a newer build of it.
fn update(engine: &str, build: &[&str]) -> Update {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (old, new) = (ad.join("library/old"), ad.join("library/new"));
    for file in build {
        put(&old.join(file), "1.0");
        put(&new.join(file), "1.1");
    }
    let game = Game { engine: engine.into(), path: old.to_string_lossy().into(), managed_install: true, ..sample_game(&ad, "title") };
    crate::installs::note_files(&ad, &game).unwrap();
    Update { _temp: temp, ad, game, old, new }
}

impl Update {
    fn run(&self) -> Result<(), String> {
        let engine = self.game.engine.parse().unwrap();
        carry_install_saves(&self.old, &self.new, &engine, &self.ad, "title")?;
        remove_replaced_install(&self.old, &self.new, &engine, None, &self.ad, "title").map(drop)
    }

    /// The names of the files that became backups, each restored to its place in the new version.
    fn restore_all(&self) -> Vec<String> {
        let game = Game { path: self.new.to_string_lossy().into(), ..self.game.clone() };
        let backups = list_saves(&game_backup_dir(&self.ad, "title"));
        backups.iter().for_each(|backup| restore_backup(Path::new(&backup.path), &game, &self.ad).unwrap());
        backups.iter().map(|backup| storage::backed_up_name(Path::new(&backup.path)).unwrap()).collect()
    }
}

#[test]
fn an_untouched_copy_goes_once_the_new_one_is_there() {
    for (engine, build, played) in [
        ("renpy", "game/script.rpy", &["log.txt", "game/script.rpyc", "game/cache/bytecode.rpyb", "game/saves/1-1-LT1.save", ".DS_Store"][..]),
        ("rpgmaker", "Game.ini", &["Save1.rxdata"]),
        ("unity", "Title_Data/app.info", &["SaveData/a/b.es3", "Title_Data/output_log.txt"]),
        ("other", "game.exe", &[]),
    ] {
        let update = update(engine, &[build]);
        played.iter().for_each(|file| put(&update.old.join(file), "played"));
        assert_eq!(update.run(), Ok(()), "{engine}");
        assert!(!update.old.exists(), "{engine}");
    }
}

/// Nobody can know every place a game saves in, so whatever turned up since is kept, and can go
/// back to where it was.
#[test]
fn what_the_reader_added_or_changed_becomes_a_backup() {
    for (engine, build, file) in [
        ("other", "game.exe", "progress/slot1.xyz"),
        ("other", "game.exe", "game.exe"),
        ("renpy", "game/script.rpy", "game/my mod.rpy"),
        ("renpy", "game/script.rpy", "game/mod.rpyc"),
        ("renpy", "game/script.rpy", "game/cache/slot1.save"),
        ("renpy", "game/script.rpy", "game/cache/progress.bin"),
        ("rpgmaker", "Game.ini", "Saves/file.bin"),
        ("rpgmaker", "Game.ini", "Data/Save1.rxdata"),
        ("kirikiri", "data.xp3", "data.ksd"),
        ("unity", "Title_Data/app.info", "Title_Data/progress"),
    ] {
        let update = update(engine, &[build]);
        put(&update.old.join(file), "the reader's");
        assert_eq!(update.run(), Ok(()), "{engine}: {file}");
        assert!(!update.old.exists());
        assert_eq!(update.restore_all().len(), 1, "{engine}: {file}");
        assert_eq!(read(&update.new.join(file)), "the reader's", "{engine}: {file}");
        // What came with the new version isn't lost by that.
        let kept = list_saves(&game_backup_dir(&update.ad, "title")).len();
        assert_eq!(kept, if file == build { 2 } else { 1 }, "{engine}: {file}");
    }
}

/// The reader finds it apart from the backups of saves, with its folder.
#[test]
fn a_file_from_an_update_is_listed_as_one() {
    let update = update("other", &["game.exe"]);
    put(&update.old.join("a/b/notes.xyz"), "the reader's");
    update.run().unwrap();
    let slots = saves_to_slots("title", &list_saves(&game_backup_dir(&update.ad, "title")), true);
    let [slot] = &slots[..] else { panic!("{}", slots.len()) };
    assert_eq!((slot.kind.as_str(), slot.display_name.as_deref(), slot.is_backup), ("file", Some("a/b/notes.xyz"), true));
}

/// Otherwise an update could take over the whole drive, or drown the saves.
#[test]
fn too_much_to_back_up_keeps_the_copy() {
    let update = update("other", &["game.exe"]);
    (0..1001).for_each(|n| put(&update.old.join(format!("notes/{n}")), &n.to_string()));
    assert_eq!(update.run(), Err("1001 files in it (0 MB) aren’t in the new version, which is too much to back up.".into()));
    assert_eq!(read(&update.old.join("notes/1000")), "1000");
    assert_eq!(list_saves(&game_backup_dir(&update.ad, "title")).len(), 0);
}

/// Parts that only moved are still there, and a Mac app often has the version in its name.
#[test]
fn what_the_new_version_has_elsewhere_is_no_backup() {
    let update = update("renpy", &["readme.txt"]);
    let in_app = |root: &Path, version: &str, file: &str| root.join(format!("Title {version}.app/Contents/Resources/autorun/{file}"));
    for (file, old, new) in [("game/script.rpy", "1", "2"), ("game/a.png", "art", "art"), ("game/b.png", "more", "art"), ("game/data.rpa", "1", "2")] {
        put(&in_app(&update.old, "1.0", file), old);
        put(&in_app(&update.new, "1.1", file), new);
    }
    let moved = "a picture that isn’t the same as another by chance ".repeat(2);
    put(&in_app(&update.old, "1.0", "game/c.png"), &moved);
    put(&in_app(&update.new, "1.1", "game/art/c.png"), &moved);
    put(&in_app(&update.old, "1.0", "game/gone.dat"), "gone");
    crate::installs::note_files(&update.ad, &update.game).unwrap();
    assert_eq!(update.run(), Ok(()));
    assert_eq!(update.restore_all(), ["gone.dat"]);
    assert_eq!(read(&in_app(&update.new, "1.1", "game/gone.dat")), "gone");
}

/// Games mark an ending or an unlocked gallery with a file that is empty or almost, and so do the
/// tools they are made with. Only the reader's says what the reader did, and where it is counts.
#[test]
fn a_small_file_of_the_readers_is_kept_whatever_else_looks_like_it() {
    for (text, played_before_import) in ["", "1", "{}"].into_iter().flat_map(|text| [(text, false), (text, true)]) {
        for file in ["flags/unlocked", "flags/ending_a.txt", "custom/state.json", "js/done"] {
            for engine in ["renpy", "rpgmaker", "unity", "other"] {
                let update = update(engine, &["game.exe"]);
                put(&update.new.join("data/.keep"), text);
                put(&update.old.join(file), text);
                if played_before_import {
                    crate::installs::note_files(&update.ad, &update.game).unwrap();
                }
                // One of the same name that belongs elsewhere is a backup already.
                let name = file.rsplit('/').next().unwrap();
                put(&update.ad.join("title/other").join(name), text);
                let origin = storage::Origin { place: Some(Place::Left("other".into())), ..Default::default() };
                let files = GameFiles::default().and(&update.ad);
                storage::keep_backup(&files, &update.ad.join("title/other").join(name), &origin, &game_backup_dir(&update.ad, "title")).unwrap();
                assert_eq!(update.run(), Ok(()), "{engine}: {file}, {text:?}");
                update.restore_all();
                assert_eq!(read(&update.new.join(file)), text, "{engine}: {file}, {text:?}");
            }
        }
    }
}

/// Once is enough, even if the reader leaves it in the backups for several updates.
#[test]
fn a_file_that_is_a_backup_already_gets_no_second_one() {
    let update = update("other", &["game.exe"]);
    put(&update.old.join("flags/unlocked"), "1");
    update.run().unwrap();
    update.restore_all();
    let count = || list_saves(&game_backup_dir(&update.ad, "title")).len();
    let before = count();
    let next = Update { _temp: tempfile::tempdir().unwrap(), ad: update.ad.clone(), game: Game { path: update.new.to_string_lossy().into(), ..update.game.clone() }, old: update.new.clone(), new: update.ad.join("library/newer") };
    put(&next.new.join("game.exe"), "1.2");
    fs::remove_file(next.old.join("flags/unlocked")).unwrap();
    crate::installs::note_files(&next.ad, &next.game).unwrap();
    put(&next.old.join("flags/unlocked"), "1");
    assert_eq!(next.run(), Ok(()));
    assert_eq!(count(), before);
}

/// Of a name that a backup can't have, or that is too long for one.
#[test]
fn a_backup_remembers_a_name_it_can_not_have() {
    let long = format!("{}.xyz", "é".repeat(120));
    for name in [&long, ".hidden", "_"].into_iter().chain(cfg!(unix).then_some(["a:b.dat", "a\\b", "dot.", "what?*"]).into_iter().flatten()) {
        let update = update("other", &["game.exe"]);
        put(&update.old.join("notes").join(name), "the reader's");
        assert_eq!(update.run(), Ok(()), "{name}");
        assert_eq!(update.restore_all(), [name]);
        assert_eq!(read(&update.new.join("notes").join(name)), "the reader's");
    }
}

/// The reader may have played a title before giving it to VNCove, in a place VNCove doesn't know.
#[test]
fn a_save_from_before_the_install_is_the_readers_too() {
    for (engine, build, file) in [
        ("rpgmaker", "Game.ini", "Saves/Save01.rvdata2"),
        ("rpgmaker", "www/js/rpg_core.js", "www/saves/file1.rpgsave"),
        ("unity", "Title_Data/app.info", "PlayerData/slot1.sav"),
        ("renpy", "game/script.rpy", "game/cache/slot1.save"),
        // By its folder, its name or its type alone.
        ("other", "game.exe", "My Saves/chapter one"),
        ("other", "game.exe", "Saves/slot1.lua"),
        ("other", "game.exe", "UserData/1.bin"),
        ("other", "game.exe", "data/AutoSave 3.dat"),
        ("other", "game.exe", "data/persistent"),
        ("other", "game.exe", "data/1.es3"),
    ] {
        let update = update(engine, &[build]);
        let (old, new) = (update.old.join(file), update.new.join(file));
        put(&old, "chapter 1");
        crate::installs::note_files(&update.ad, &update.game).unwrap();
        // Another save there is no copy of it, whatever its size and date.
        put(&new, "chapter 2");
        fs::File::options().write(true).open(&new).unwrap().set_modified(fs::metadata(&old).unwrap().modified().unwrap()).unwrap();
        assert_eq!(update.run(), Ok(()), "{engine}: {file}");
        assert_eq!(update.restore_all().len(), 1);
        assert_eq!(read(&new), "chapter 1");
    }
}

/// Otherwise every update of such a title would fill its backups with old parts of the game.
#[test]
fn parts_of_a_game_that_only_sound_like_saves_are_no_backups() {
    for (engine, build, file) in [
        ("renpy", "game/script.rpy", "game/gui/button/slot_idle_background.png"),
        ("renpy", "game/script.rpy", "renpy/common/_layout/classic_load_save.rpym"),
        ("renpy", "Save the Orchard-1.0/game/script.rpy", "Save the Orchard-1.0/readme.txt"),
        ("rpgmaker", "js/rpg_core.js", "js/plugins/SaveCore.js"),
        ("rpgmaker", "Game.ini", "Audio/SE/Save.ogg"),
        ("rpgmaker", "Game.ini", "Data/Map001.rvdata2"),
        ("unity", "Save the Orchard_Data/app.info", "Save the Orchard_Data/sharedassets0.assets"),
        ("unity", "Title_Data/app.info", "Title_Data/Managed/SaveSystem.dll"),
        ("unity", "Title_Data/app.info", "Title_Data/StreamingAssets/catalog.json"),
    ] {
        let update = update(engine, &[build]);
        put(&update.old.join(file), "1.0");
        put(&update.new.join(file), "1.1");
        crate::installs::note_files(&update.ad, &update.game).unwrap();
        assert_eq!(update.run(), Ok(()), "{engine}: {file}");
        assert_eq!(list_saves(&game_backup_dir(&update.ad, "title")).len(), 0, "{engine}: {file}");
    }
}

#[test]
fn a_copy_that_vncove_knows_too_little_about_stays() {
    let update = update("other", &["game.exe"]);
    fs::remove_dir_all(update.ad.join("installs")).unwrap();
    assert!(update.run().is_err());
    assert!(update.old.join("game.exe").exists());
}

#[test]
#[cfg(unix)]
fn a_copy_that_can_not_be_read_stays() {
    use std::os::unix::fs::PermissionsExt;
    for (locked, mode) in [("save", 0o000), ("save", 0o311), ("save/file1.rpgsave", 0o000), ("notes", 0o000)] {
        let update = update("rpgmaker", &["js/rpg_core.js"]);
        put(&update.old.join("save/file1.rpgsave"), "progress");
        put(&update.old.join("notes/route.txt"), "progress");
        put(&update.new.join("notes/route.txt"), "progress");
        let locked = update.old.join(locked);
        let was = fs::metadata(&locked).unwrap().permissions();
        fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
        let outcome = update.run();
        fs::set_permissions(&locked, was).unwrap();
        assert!(outcome.is_err(), "{}", locked.display());
        assert_eq!(read(&update.old.join("save/file1.rpgsave")), "progress");
    }
}

/// The saves may have gone missing between the copy and the cleanup.
#[test]
fn the_old_saves_are_compared_with_what_is_really_there() {
    let update = update("rpgmaker", &["js/rpg_core.js"]);
    put(&update.old.join("save/file1.rpgsave"), "progress");
    let clean = || remove_replaced_install(&update.old, &update.new, &Engine::RpgMaker, None, &update.ad, "title");
    assert!(clean().unwrap_err().contains("file1.rpgsave"));
    put(&update.new.join("save/file1.rpgsave"), "something else");
    assert!(clean().is_err());
    // A backup counts too.
    let files = GameFiles::title(&update.old);
    backup_save(&files, &update.old.join("save/file1.rpgsave"), &game_backup_dir(&update.ad, "title")).unwrap();
    assert_eq!(clean(), Ok(0));
}

/// Fonts and translations that VNCove adds are its own, and it can add them again.
#[test]
fn what_vncove_changes_is_not_the_readers() {
    let update = update("renpy", &["game/script.rpy"]);
    let title = crate::security::approval::Title::new(&update.game, &update.ad);
    put(&update.old.join("game/reader.rpy"), "the reader's");
    title.edit(|| put(&update.old.join("game/script.rpy"), "VNCove's"));
    assert_eq!(update.run(), Ok(()));
    assert_eq!(update.restore_all(), ["reader.rpy"]);
}

/// The reader goes on from the save they had, and a slot that comes with the new build must not
/// look like the latest one.
#[test]
fn saves_that_come_with_a_build_never_come_before_the_readers() {
    let update = update("renpy", &["game/script.rpy"]);
    let saves = |root: &Path| root.join("game/saves");
    let date = |days: u64| std::time::UNIX_EPOCH + std::time::Duration::from_secs(20_000 * 86_400 + days * 86_400);
    let dated = |path: &Path, text: &str, days: u64| {
        put(path, text);
        fs::File::options().write(true).open(path).unwrap().set_modified(date(days)).unwrap();
    };
    dated(&saves(&update.old).join("1-1-LT1.save"), "the reader's", 5);
    // This one is in the sandbox, and Ren'Py opens the newest copy it finds.
    dated(&places(&update.game, &update.ad).dirs[0].join("2-1-LT1.save"), "also the reader's", 3);
    for slot in ["1-1", "2-1", "3-1"] {
        dated(&saves(&update.new).join(format!("{slot}-LT1.save")), "the developer's", 900);
    }
    update.run().unwrap();
    let game = Game { path: update.new.to_string_lossy().into(), ..update.game.clone() };
    let slots = crate::cores::get_by_str("renpy").list_slots(&crate::cores::SaveCtx::of(&game, &update.ad));
    let listed: Vec<_> = slots.iter().map(|slot| (&slot.slot_name[..3], read(Path::new(&slot.file_path)))).collect();
    assert_eq!(listed, [("1-1", "the reader's".into()), ("2-1", "also the reader's".into()), ("3-1", "the developer's".into())]);
    assert_eq!(fs::metadata(saves(&update.new).join("1-1-LT1.save")).unwrap().modified().unwrap(), date(5));
    // Both versions of the slot they shared are in the backups.
    let mut kept: Vec<_> = list_saves(&game_backup_dir(&update.ad, "title")).iter().map(|b| read(Path::new(&b.path))).collect();
    kept.sort();
    assert_eq!(kept, ["the developer's", "the reader's"]);
}

/// "Replace install" is what VNCove offers once the old folder is gone. The reader's saves are then
/// only outside of it, in a folder that only the new build can name.
#[test]
fn saves_that_come_with_a_build_never_come_first_when_the_old_one_is_gone() {
    for sandboxed in [true, false] {
        let update = update("renpy", &["game/script.rpy"]);
        for root in [&update.old, &update.new] {
            put(&root.join("game/options.rpy"), "define config.save_directory = \"Story-123\"\n");
        }
        let game = Game { sandboxed, ..update.game.clone() };
        let own = places(&game, &update.ad).dirs[0].join("1-1-LT1.save");
        assert!(own.parent().unwrap().ends_with("Story-123") && !own.starts_with(&update.old));
        put(&own, "the reader's");
        let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::File::options().write(true).open(&own).unwrap().set_modified(date).unwrap();
        put(&update.new.join("game/saves/1-1-LT1.save"), "the developer's");
        put(&update.new.join("game/saves/2-1-LT1.save"), "the developer's");
        fs::remove_dir_all(&update.old).unwrap();

        carry_install_saves(&update.old, &update.new, &Engine::RenPy, &update.ad, "title").unwrap();
        let game = Game { path: update.new.to_string_lossy().into(), ..game };
        let slots = crate::cores::get_by_str("renpy").list_slots(&crate::cores::SaveCtx::of(&game, &update.ad));
        assert_eq!(slots.first().map(|slot| read(Path::new(&slot.file_path))), Some("the reader's".into()), "sandboxed: {sandboxed}");
        let modified = |path: &Path| fs::metadata(path).unwrap().modified().unwrap();
        assert_eq!(modified(&own), date);
        assert!(["1-1", "2-1"].iter().all(|slot| modified(&update.new.join(format!("game/saves/{slot}-LT1.save"))) < date));
    }
}

/// The reader may have unpacked the new build and played it before telling VNCove.
#[test]
fn a_folder_the_reader_chose_keeps_its_newer_saves() {
    for (old, new, wins) in [(1, 9, "played there"), (9, 1, "played here")] {
        let update = update("rpgmaker", &["js/rpg_core.js"]);
        for (root, text, secs) in [(&update.old, "played here", old), (&update.new, "played there", new)] {
            let save = root.join("save/file1.rpgsave");
            put(&save, text);
            let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000 + secs);
            fs::File::options().write(true).open(save).unwrap().set_modified(date).unwrap();
        }
        carry_saves(&update.old, &update.new, &Engine::RpgMaker, &update.ad, "title", false).unwrap();
        assert_eq!(read(&update.new.join("save/file1.rpgsave")), wins);
        assert_eq!(list_saves(&game_backup_dir(&update.ad, "title")).len(), 2);
    }
}

/// History names folders of the build that is gone.
#[test]
fn a_session_from_before_an_update_can_be_restored() {
    for app in ["", "Title.app/Contents/Resources/autorun/"] {
        let update = update("renpy", &[&format!("{app}game/script.rpy")]);
        let save = |root: &Path| root.join(format!("{app}game/saves/1-1-LT1.save"));
        put(&save(&update.old), "chapter 1");
        history::protect(&update.game, &update.ad, "Before updating title").unwrap();
        update.run().unwrap();
        let game = Game { path: update.new.to_string_lossy().into(), ..update.game.clone() };
        put(&save(&update.new), "chapter 2");
        history::run(&game, &update.ad, "restore", 1, None).unwrap();
        assert_eq!(read(&save(&update.new)), "chapter 1");
    }
}

/// What the reader last chose by a restore stays their choice in the new build.
#[test]
fn restores_from_before_an_update_still_count() {
    let update = update("renpy", &["game/script.rpy"]);
    let saves = |root: &Path| root.join("game/saves");
    put(&saves(&update.old).join("1-1-LT1.save"), "chapter 1");
    history::protect(&update.game, &update.ad, "earlier").unwrap();
    put(&saves(&update.old).join("1-1-LT1.save"), "chapter 2");
    put(&saves(&update.old).join("2-1-LT1.save"), "chapter 2");
    history::run(&update.game, &update.ad, "restore", 1, None).unwrap();
    let engine = Engine::RenPy;
    carry_install_saves(&update.old, &update.new, &engine, &update.ad, "title").unwrap();
    let game = Game { path: update.new.to_string_lossy().into(), ..update.game.clone() };
    history::follow_update(&update.game, &game, &update.ad).unwrap();
    remove_replaced_install(&update.old, &update.new, &engine, None, &update.ad, "title").unwrap();
    let names = |found: Restored| found.into_keys().collect::<Vec<_>>();
    assert_eq!(names(history::restored(&game, &update.ad).unwrap()), [saves(&update.new).join("1-1-LT1.save")]);
    assert_eq!(names(history::removed(&game, &update.ad).unwrap()), [saves(&update.new).join("2-1-LT1.save")]);
}

/// Every copy of a file's contents that the reader still has.
fn copies(ad: &Path, text: &str) -> usize {
    let files = walkdir::WalkDir::new(ad).into_iter().filter_map(Result::ok).filter(|entry| entry.file_type().is_file());
    files.filter(|entry| fs::read(entry.path()).is_ok_and(|found| found == text.as_bytes())).count()
}

/// No list of names or types can tell every save from a part of the game, so whatever an update
/// can't account for has to be there afterwards.
#[test]
fn nothing_goes_missing_whatever_its_name() {
    // The same numbers every time, and so the same files.
    let mut state = 0x5eed_u64;
    let mut random = move |below: usize| {
        state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize % below
    };
    let kinds = [
        "", ".save", ".dat", ".json", ".rvdata2", ".xyz", ".png", ".rpy", ".rpyc", ".rpyb", ".pyc", ".lua", ".dll", ".assets", ".log", ".txt", ".bin", ".js",
    ];
    let builds = [("renpy", "game/script.rpy"), ("rpgmaker", "Game.ini"), ("rpgmaker", "js/rpg_core.js"), ("unity", "Title_Data/app.info"), ("other", "game.exe")];
    for number in 0..200 {
        let mut word = |letters: &str| (0..1 + random(12)).map(|_| letters.chars().nth(random(letters.chars().count())).unwrap()).collect::<String>();
        let words = ["abcXYZ019 _-", "aeio.1", "セーブ存档é"].map(&mut word);
        let (first, second) = (words[random(3)].trim_matches([' ', '.']), words[random(3)].trim_matches([' ', '.']));
        let folders = ["".into(), "game/".into(), "game/cache/".into(), "js/".into(), "Title_Data/".into(), "Data/".into(), "My Saves/".into(), "lib/__pycache__/".into(), format!("x{first}/"), format!("x{first}/y{second}/")];
        let file = format!("{}{second}n{number}{}", folders[random(folders.len())], kinds[random(kinds.len())]);
        let (engine, build) = builds[random(builds.len())];
        let update = update(engine, &[build]);
        // A file with next to nothing in it isn't the same as another one like it elsewhere.
        let small = [None, None, Some(""), Some("1"), Some("{}")][random(5)];
        let text = small.map_or_else(|| format!("contents {number}"), str::to_owned);
        if small.is_some() {
            ["data/.keep", "lib/empty.txt"].iter().for_each(|file| put(&update.new.join(file), &text));
        }
        put(&update.old.join(&file), &text);
        // Pictures of the saves, and a part of the game in the same folder.
        put(&update.old.join(&file).with_file_name("01.png"), "picture");
        if random(4) > 0 {
            crate::installs::note_files(&update.ad, &update.game).unwrap();
        }
        let done = update.run();
        if small.is_none() {
            assert!(copies(&update.ad, &text) > 0, "{engine}: {file}: {done:?}");
        } else if !update.old.join(&file).exists() {
            update.restore_all();
            assert_eq!(read(&update.new.join(&file)), text, "{engine}: {file}: {done:?}");
        }
    }
}

#[test]
fn saves_with_names_nobody_foresaw_are_still_there() {
    for file in [
        "My Saves/chapter one", "My Saves/01.rvdata2", "My Saves/01.dat", "Save Data/01.dat", "My Saves/Save01.rvdata2",
        "Data/PlayerProgress.json", "Data/Auto01.rvdata2", "Data/Quick01.rvdata2", "セーブデータ/01.rvdata2",
    ] {
        // With and without the new build having a file there, and a picture beside the save.
        for (picture, shipped) in [(false, false), (true, false), (false, true), (true, true)] {
            let update = update("rpgmaker", &["Game.ini", "Game.exe"]);
            put(&update.old.join(file), "saved chapter");
            if picture {
                put(&update.old.join(file).with_file_name("01.png"), "picture");
            }
            if shipped {
                put(&update.new.join(file), "the developer's");
            }
            crate::installs::note_files(&update.ad, &update.game).unwrap();
            let done = update.run();
            assert!(copies(&update.ad, "saved chapter") > 0, "{file}, {picture}, {shipped}: {done:?}");
        }
    }
}
