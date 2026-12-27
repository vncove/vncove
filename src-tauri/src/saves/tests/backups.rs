//! A backup goes back to the place it came from, or nowhere.
use super::*;

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|_| "missing".into())
}

fn title(ad: &Path, id: &str, engine: &str) -> (Game, Vec<PathBuf>) {
    let game = Game { engine: engine.into(), ..sample_game(ad, id) };
    fs::create_dir_all(&game.path).unwrap();
    let dirs = places(&game, ad).dirs;
    (game, dirs)
}

fn kept(ad: &Path, game: &Game) -> Vec<String> {
    let mut texts: Vec<_> = list_saves(&game_backup_dir(ad, &game.id)).iter().map(|b| read(Path::new(&b.path))).collect();
    texts.sort();
    texts
}

/// Backups from before VNCove noted a folder. Two saves of that name could be meant.
#[test]
fn a_backup_without_a_folder_only_replaces_the_one_save_it_can_be() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    for (id, live, goes_to) in [
        ("none", &[][..], Some("save1.dat")),
        ("nested", &["profile/save1.dat"], Some("profile/save1.dat")),
        ("two", &["a/save1.dat", "b/save1.dat"], None),
    ] {
        let (game, dirs) = title(&ad, id, "unity");
        live.iter().for_each(|save| put(&dirs[0].join(save), save));
        let backup = game_backup_dir(&ad, id).join("import-00000000_save1.dat");
        put(&backup, "old");
        assert_eq!(restore_game_save(&backup, &game, &ad).is_ok(), goes_to.is_some(), "{id}");
        for save in live {
            assert_eq!(read(&dirs[0].join(save)), if goes_to == Some(save) { "old" } else { save }, "{id}");
        }
        if let Some(save) = goes_to {
            assert_eq!(read(&dirs[0].join(save)), "old", "{id}");
            // What it replaced can be restored in turn.
            assert_eq!(kept(&ad, &game), [&["old"], live].concat(), "{id}");
        }
    }
}

/// The folder may be gone, or be another title's by now. Only the title's own places will do.
#[test]
fn a_backup_never_goes_to_a_folder_outside_the_title() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (game, dirs) = title(&ad, "title", "unity");
    let elsewhere = ad.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    let note = |text: serde_json::Value| {
        let backup = game_backup_dir(&ad, "title").join("local-1_save1.dat");
        put(&backup, "backup");
        put(&backup.with_file_name(".origins").join("local-1_save1.dat"), &text.to_string());
        restore_game_save(&backup, &game, &ad)
    };
    for origin in [
        serde_json::json!(elsewhere),
        serde_json::json!({"folder": elsewhere, "place": null}),
        serde_json::json!({"folder": null, "place": {"home": "../../../elsewhere"}}),
        serde_json::json!({"folder": null, "place": {"sandbox": "../elsewhere"}}),
        serde_json::json!({"folder": null, "place": {"title": "Title_Data"}}),
        serde_json::json!({"folder": null, "place": null}),
        serde_json::json!("nonsense"),
    ] {
        assert!(note(origin.clone()).is_err(), "{origin}");
    }
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(!ad.join("title/Title_Data").exists());
    // After an update or a switch the folder has another name, and the place is still the same.
    note(serde_json::json!({"folder": elsewhere, "place": {"home": "profile"}})).unwrap();
    assert_eq!(read(&dirs[0].join("profile/save1.dat")), "backup");
    // Notes from before were only the folder.
    note(serde_json::json!(dirs[0].join("old profile"))).unwrap();
    assert_eq!(read(&dirs[0].join("old profile/save1.dat")), "backup");
}

/// An engine that keeps its saves in several folders takes one in any of them, but only if the note
/// names a folder at all.
#[test]
fn a_backup_with_a_nonsense_folder_goes_nowhere() {
    for engine in ["renpy", "unity"] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let (game, dirs) = title(&ad, "title", engine);
        let kinds = ["left", "game", "home", "title", "sandbox"];
        for (kind, way) in kinds.into_iter().flat_map(|kind| ["../../outside", "/outside", "a/../../b"].map(|way| (kind, way))) {
            let backup = game_backup_dir(&ad, "title").join("local-1_save1.dat");
            put(&backup, "backup");
            let note = serde_json::json!({"folder": null, "place": {kind: way}});
            put(&backup.with_file_name(".origins").join("local-1_save1.dat"), &note.to_string());
            assert!(restore_game_save(&backup, &game, &ad).is_err(), "{engine}: {kind} {way}");
            assert!(dirs.iter().all(|dir| !dir.join("save1.dat").exists()), "{engine}: {kind} {way}");
        }
    }
}

/// Windows drops a dot or a space at the end of a name.
#[test]
fn a_shortened_name_ends_like_a_name() {
    for start in 150..250 {
        for (last, end) in [(" ", ""), (".", ""), (" ", ".dat"), (". ", ""), (".", " ")] {
            let name = format!("{}{last}{}{end}", "a".repeat(start), "b".repeat(100));
            let (backup, own) = storage::name_backup("local-1", &name);
            assert!(!backup.ends_with([' ', '.']) && backup.len() < 250, "{backup:?}");
            assert_eq!(own, Some(name));
        }
    }
}

/// An archive can come from anyone.
#[test]
fn an_archive_brings_saves_and_no_programs() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let pack = ad.join("pack.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for name in ["mod.pck", "run.GD", "a.exe", "save.ocx", "b.js.", "profile/plugin.dll", ".hidden", "profile/save.dat"] {
        zip.start_file(format!("live_saves/0/{name}"), options).unwrap();
        std::io::Write::write_all(&mut zip, name.as_bytes()).unwrap();
    }
    zip.start_file("manifest.json", options).unwrap();
    let origins = serde_json::json!({"live_saves/0/profile/save.dat": {"home": "../../out"}});
    let manifest = serde_json::json!({"version": 1, "game_id": "g", "title": "T", "engine": "godot", "exported_at": "", "origins": origins});
    std::io::Write::write_all(&mut zip, manifest.to_string().as_bytes()).unwrap();
    zip.finish().unwrap();
    import_game_progress(&ad, "g", "T", "godot", true, &pack).unwrap();
    let (game, dirs) = title(&ad, "g", "godot");
    assert_eq!(kept(&ad, &game), ["profile/save.dat"]);
    // It says it belongs outside the title, and there is no telling where it does belong.
    let backup = &list_saves(&game_backup_dir(&ad, "g"))[0];
    assert!(restore_game_save(Path::new(&backup.path), &game, &ad).is_err());
    assert!(!dirs[0].join("save.dat").exists());
}

/// An archive with these files, and where each belongs.
fn pack(ad: &Path, files: &[(&str, serde_json::Value)]) -> PathBuf {
    let pack = ad.join(format!("{}.zip", files.len()));
    let mut zip = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for (name, _) in files {
        zip.start_file(*name, options).unwrap();
        std::io::Write::write_all(&mut zip, name.as_bytes()).unwrap();
    }
    zip.start_file("manifest.json", options).unwrap();
    let origins: serde_json::Map<_, _> = files.iter().filter(|(_, place)| !place.is_null()).map(|(name, place)| (name.to_string(), place.clone())).collect();
    let manifest = serde_json::json!({"version": 1, "game_id": "g", "title": "T", "engine": "unity", "exported_at": "", "origins": origins});
    std::io::Write::write_all(&mut zip, manifest.to_string().as_bytes()).unwrap();
    zip.finish().unwrap();
    pack
}

/// A sandbox also holds settings that programs obey, and the game's own folder holds the game.
#[test]
fn an_archive_only_brings_saves_into_a_sandbox_or_a_game() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let to = |place: &str| serde_json::json!({ place: "deep" });
    let pack = pack(&ad, &[
        ("live_saves/0/settings.txt", to("sandbox")),
        ("live_saves/0/map.json", to("left")),
        ("backups/local-1_start.cfg", to("sandbox")),
        ("sandbox/x/other.txt", serde_json::Value::Null),
        ("sandbox/x/save1.wsf", to("sandbox")),
        ("sandbox/x/save1.dat.hta", to("home")),
        ("sandbox/x/save1.dat", to("sandbox")),
        ("sandbox/x/save2.dat", to("left")),
        ("live_saves/0/settings2.json", to("home")),
    ]);
    import_game_progress(&ad, "g", "T", "unity", true, &pack).unwrap();
    let (game, _) = title(&ad, "g", "unity");
    assert_eq!(kept(&ad, &game), ["live_saves/0/settings2.json", "sandbox/x/save1.dat", "sandbox/x/save2.dat"]);
}

/// Another computer may read them as something else.
#[test]
fn an_archive_brings_no_name_that_windows_would_change() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let names = ["NUL", "con.dat", "COM1.sav", "save1.dat.", "save1.dat ", "save1.dat"];
    let files = names.map(|name| (format!("live_saves/0/{name}"), serde_json::Value::Null));
    let pack = pack(&ad, &files.each_ref().map(|(name, place)| (name.as_str(), place.clone())));
    import_game_progress(&ad, "g", "T", "unity", true, &pack).unwrap();
    let (game, _) = title(&ad, "g", "unity");
    assert_eq!(kept(&ad, &game), ["live_saves/0/save1.dat"]);
}

/// Where the backups were before, after an import that fails halfway.
#[test]
fn a_broken_archive_changes_no_note() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let home = |way: &str| serde_json::json!({ "home": way });
    let backups = game_backup_dir(&ad, "g");
    let found = || {
        let files = walkdir::WalkDir::new(&backups).into_iter().flatten().filter(|entry| entry.file_type().is_file());
        files.map(|entry| (entry.path().to_owned(), read(entry.path()))).collect::<std::collections::BTreeMap<_, _>>()
    };
    let good = [("live_saves/0/a.dat", home("a"))];
    import_game_progress(&ad, "g", "T", "unity", true, &pack(&ad, &good)).unwrap();
    // Its backup is gone, and the note is still there.
    let backup = list_saves(&backups).remove(0);
    fs::remove_file(&backup.path).unwrap();
    let note = backups.join(".origins").join(&backup.name);
    put(&note, "from before");
    let before = found();
    let broken = [good[0].clone(), ("live_saves/0/b.dat", home("b")), ("live_saves/../c.dat", home("c"))];
    assert!(import_game_progress(&ad, "g", "T", "unity", true, &pack(&ad, &broken)).is_err());
    assert_eq!(found(), before);
}

/// Folders and files called anything that this system allows go back to where they were.
#[test]
#[cfg(unix)]
fn progress_comes_back_under_the_same_names() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (game, dirs) = title(&ad, "title", "unity");
    let long = format!("save{}.dat", "a".repeat(240));
    let saves = ["Profile: Alice/save1.dat", "Profile: Bob/save1.dat", "back\\slash/save1.dat", "dot./aux/save1.dat", &long].map(|save| dirs[0].join(save));
    saves.iter().for_each(|save| put(save, "same"));
    let zip = ad.join("pack.zip");
    export_game_progress(&ad, "title", "T", "unity", true, &places(&game, &ad), &zip).unwrap();
    saves.iter().for_each(|save| fs::remove_file(save).unwrap());
    import_game_progress(&ad, "title", "T", "unity", true, &zip).unwrap();
    let backups = list_saves(&game_backup_dir(&ad, "title"));
    assert_eq!(backups.len(), saves.len());
    // A copy of a backup keeps the name too.
    export_game_progress(&ad, "title", "T", "unity", true, &places(&game, &ad), &zip).unwrap();
    import_game_progress(&ad, "title", "T", "unity", true, &zip).unwrap();
    assert_eq!(list_saves(&game_backup_dir(&ad, "title")).len(), saves.len());
    for backup in backups {
        restore_game_save(Path::new(&backup.path), &game, &ad).unwrap();
    }
    assert_eq!(saves.each_ref().map(|save| read(save)), ["same"; 5]);
    assert!(!dirs[0].join("save1.dat").exists());
}

/// Ren'Py's keys say whose saves a game trusts.
#[test]
fn a_demos_keys_stay_with_the_demo() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let [(demo, from), (full, to)] = ["demo", "full"].map(|id| title(&ad, id, "renpy"));
    put(&from[0].join("1-1-LT1.save"), "progress");
    let keys = from[0].with_file_name("tokens").join("security_keys.txt");
    put(&keys, "key");
    copy_saves_between_games(&ad, &demo, &full).unwrap();
    assert_eq!(read(&to[0].join("1-1-LT1.save")), "progress");
    let root = sandbox::sandbox_root(&ad, "full");
    let found = walkdir::WalkDir::new(root).into_iter().flatten().filter(|entry| entry.file_name() == "security_keys.txt").count();
    assert_eq!(found, 0, "{}", keys.display());
}

/// Two profiles can hold the same bytes under the same name.
#[test]
fn equal_saves_from_two_folders_go_back_to_both() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (game, dirs) = title(&ad, "title", "unity");
    let saves = ["a/save1.dat", "b/save1.dat"].map(|save| dirs[0].join(save));
    saves.iter().for_each(|save| put(save, "same"));
    let pack = ad.join("pack.zip");
    export_game_progress(&ad, "title", "T", "unity", true, &places(&game, &ad), &pack).unwrap();
    saves.iter().for_each(|save| fs::remove_file(save).unwrap());
    for _ in 0..2 {
        import_game_progress(&ad, "title", "T", "unity", true, &pack).unwrap();
        assert_eq!(kept(&ad, &game), ["same", "same"]);
    }
    for backup in list_saves(&game_backup_dir(&ad, "title")) {
        restore_game_save(Path::new(&backup.path), &game, &ad).unwrap();
    }
    assert_eq!(saves.each_ref().map(|save| read(save)), ["same", "same"]);
}

/// Put all of these in a Unity title's save folder, export them and import them again.
#[cfg(unix)]
fn there_and_back(saves: impl Iterator<Item = String>) -> (usize, Vec<String>) {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = Game { engine: "unity".into(), sandboxed: true, ..sample_game(&ad, "title") };
    let places = places(&game, &ad);
    for (number, save) in saves.enumerate() {
        let save = places.dirs[0].join(save);
        fs::create_dir_all(save.parent().unwrap()).unwrap();
        fs::write(save, format!("save {number}")).unwrap();
    }
    let pack = ad.join("progress.zip");
    let count = export_game_progress(&ad, "title", "T", "unity", true, &places, &pack).unwrap();
    import_game_progress(&ad, "other", "T", "unity", true, &pack).unwrap();
    let backups = list_saves(&game_backup_dir(&ad, "other"));
    (count, backups.iter().map(|backup| fs::read_to_string(&backup.path).unwrap()).collect())
}

/// Whatever VNCove exports, it can import.
#[test]
#[cfg(unix)]
fn every_export_can_be_imported() {
    // JSON takes six bytes for each of these, so the list of folders gets longer than 4 MB.
    let deep = format!("{0}/{0}/{0}", "\u{1}".repeat(240));
    let (count, back) = there_and_back((0..480).map(|n| format!("{deep}/save{n}.dat")));
    assert_eq!((count, back.len()), (480, 480));
    // Characters that a path in an archive can't have. Two names may differ in nothing else.
    let (count, back) = there_and_back(["a:b/save.dat", "a\\b/save.dat", "a_b/save.dat"].map(String::from).into_iter());
    assert_eq!((count, back.len()), (3, 3));
}

#[test]
#[cfg(unix)]
#[ignore = "started by an_import_holds_few_files_open, which limits how many it may open"]
fn import_child() {
    assert_eq!(there_and_back((0..120).map(|n| format!("save{n}.dat"))).1.len(), 120);
}

#[test]
#[cfg(unix)]
fn an_import_holds_few_files_open() {
    let child = std::process::Command::new("sh")
        .args(["-c", "ulimit -n 64 && exec \"$0\" --exact saves::tests::backups::import_child --ignored"])
        .arg(std::env::current_exe().unwrap())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&child.stdout);
    assert!(child.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&child.stderr));
}

/// It leaves nothing behind when it stops halfway.
#[test]
fn a_broken_archive_adds_no_backups() {
    use std::io::Write;
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let pack = ad.join("pack.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
    let manifest = serde_json::json!({"version": 1, "game_id": "g", "title": "T", "engine": "unity", "exported_at": "",
        "origins": {"live_saves/0/a.dat": {"home": ""}}});
    for (name, text) in [("manifest.json", manifest.to_string()), ("live_saves/0/a.dat", "a".into()), ("live_saves/0/../b.dat", "b".into())] {
        zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
    assert!(import_game_progress(&ad, "g", "T", "unity", true, &pack).is_err());
    let left = walkdir::WalkDir::new(game_backup_dir(&ad, "g")).into_iter().flatten().filter(|entry| entry.file_type().is_file()).count();
    assert_eq!(left, 0);
}
