use super::*;
use std::io::Write;

fn put(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

#[test]
fn local_backups_are_unique_restore_to_the_source_and_reject_stale_origins() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let game = sample_game(root, "backup-source");
    let live = Path::new(&game.path).join("game/saves/1_2.save");
    let primary = places(&game, root).dirs[0].join("1_2.save");
    put(&live, "older");
    put(&primary, "unrelated");
    let dir = game_backup_dir(root, &game.id);
    let a = backup_save(&GameFiles::default().and(root), &live, &dir).unwrap();
    put(&live, "newer");
    let b = backup_save(&GameFiles::default().and(root), &live, &dir).unwrap();
    assert_ne!(a, b);
    assert_eq!(list_saves(&dir).len(), 2);
    assert_eq!(fs::read_to_string(&b).unwrap(), "newer");
    restore_game_save(&a, &game, root).unwrap();
    assert_eq!(fs::read_to_string(&live).unwrap(), "older");
    assert_eq!(fs::read_to_string(&primary).unwrap(), "unrelated");
    let changed = sample_game(root, "different");
    assert!(restore_game_save(&a, &changed, root).is_err());
    assert_eq!(fs::read_to_string(&primary).unwrap(), "unrelated");
}

#[test]
fn managed_cleanup_refuses_roots_and_external_paths() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().join("app");
    let lib = ad.join("library");
    let other = temp.path().join("linked");
    put(&lib.join("first/title"), "A");
    put(&lib.join("second/title"), "B");
    put(&other.join("title"), "linked");
    for path in [&ad, &lib, &other] {
        assert!(remove_managed_install(path, Some(&lib), &ad).is_err());
    }
    remove_managed_install(&lib.join("first"), Some(&lib), &ad).unwrap();
    assert!(!lib.join("first").exists());
    assert!(lib.join("second/title").exists());
    assert!(other.join("title").exists());
}

#[test]
fn managed_cleanup_drops_only_an_empty_zip_wrapper() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().join("app");
    let lib = ad.join("library");
    put(&lib.join("Game-v2/Game/game/script.rpy"), "A");
    put(&lib.join("Shared/One/game/script.rpy"), "B");
    put(&lib.join("Shared/Two/game/script.rpy"), "C");
    remove_managed_install(&lib.join("Game-v2/Game"), Some(&lib), &ad).unwrap();
    assert!(!lib.join("Game-v2").exists());
    remove_managed_install(&lib.join("Shared/One"), Some(&lib), &ad).unwrap();
    assert!(lib.join("Shared/Two/game/script.rpy").exists());
    remove_managed_install(&lib.join("Shared/Two"), Some(&lib), &ad).unwrap();
    assert!(!lib.join("Shared").exists());
    assert!(lib.is_dir());
}

#[test]
fn purge_prefers_configured_host_folder_and_leaves_unrelated_files() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let game = Game { sandboxed: false, ..sample_game(root, "ExternalTitle") };
    put(
        &Path::new(&game.path).join("game/options.rpy"),
        "define config.save_directory = \"Actual-123\"\n",
    );
    let host = root.join(if cfg!(target_os = "macos") {
        "Library/RenPy"
    } else {
        ".renpy"
    });
    let actual = host.join("Actual-123");
    let unrelated = host.join("ExternalTitle");
    put(&actual.join("1.save"), "owned");
    put(&actual.join("notes.txt"), "notes");
    put(&unrelated.join("1.save"), "unrelated");
    let verified = ownership::verified_host_dir(&game, root);
    ownership::purge_candidates(
        &game,
        root,
        &[],
        verified,
        vec![actual.clone(), unrelated.clone()],
    )
    .unwrap();
    assert!(!actual.join("1.save").exists());
    assert!(actual.join("notes.txt").exists());
    assert!(unrelated.join("1.save").exists());
}

#[test]
fn removing_a_title_takes_every_cover_of_it_and_no_other() {
    let temp = tempfile::tempdir().unwrap();
    let covers = temp.path().join("covers");
    let own = ["one.jpg", "one.png", "one-v1.jpg", "one-v22.webp"];
    let others = ["one2.jpg", "two.jpg", "two-one.jpg"];
    for name in own.iter().chain(&others) {
        put(&covers.join(name), "cover");
    }
    purge_app_data_for_game(temp.path(), "one", None).unwrap();
    assert!(own.iter().all(|name| !covers.join(name).exists()));
    assert!(others.iter().all(|name| covers.join(name).exists()));
}

#[test]
fn shared_saves_block_purge_before_deleting_any_slots() {
    let temp = tempfile::tempdir().unwrap();
    let game = sample_game(temp.path(), "SharedSlotFixture");
    let other = Game {
        id: "Other".into(),
        ..game.clone()
    };
    let slot = Path::new(&game.path).join("game/saves/1.save");
    put(&slot, "shared");
    assert!(purge_live_saves(&game, temp.path(), &[other]).is_err());
    assert!(slot.exists());
}

#[test]
fn demo_transfer_counts_nested_saves_and_preserves_collisions() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let demo = sample_game(root, "demo-transfer-fixture");
    let full = sample_game(root, "full-transfer-fixture");
    let a = sandbox::sandbox_root(root, &demo.id).join("home/RenPy/shared");
    let b = sandbox::sandbox_root(root, &full.id).join("home/RenPy/shared");
    put(&a.join("1.save"), "demo");
    put(&a.join("2.save"), "new");
    put(&b.join("1.save"), "full");
    let summary = copy_saves_between_games(root, &demo, &full).unwrap();
    assert_eq!((summary.saves_copied, summary.conflicts_skipped), (1, 1));
    assert_eq!(fs::read_to_string(b.join("1.save")).unwrap(), "full");
    assert_eq!(fs::read_to_string(b.join("2.save")).unwrap(), "new");
    assert_eq!(
        copy_saves_between_games(root, &demo, &full)
            .unwrap()
            .saves_copied,
        0
    );
}

#[test]
fn an_update_keeps_the_readers_save_and_backs_up_the_one_that_came_with_it() {
    for (engine, folder, slot) in [
        (Engine::RenPy, "game/saves", "1.save"),
        (Engine::RpgMaker, "save", "file1.rpgsave"),
        (Engine::Unity, "SaveData", "slot.dat"),
        (Engine::Godot, "user", "slot.save"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path();
        let old = ad.join("old");
        let new = ad.join("new");
        put(&old.join(folder).join(slot), "old");
        put(&old.join(folder).join("other.save"), "another");
        put(&new.join(folder).join(slot), "new");
        assert_eq!(
            carry_install_saves(&old, &new, &engine, ad, "id").unwrap(),
            1
        );
        assert_eq!(
            fs::read_to_string(new.join(folder).join(slot)).unwrap(),
            "old"
        );
        assert_eq!(
            fs::read_to_string(new.join(folder).join("other.save")).unwrap(),
            "another"
        );
        let backups = list_saves(&game_backup_dir(ad, "id"));
        let mut kept: Vec<_> = backups.iter().map(|b| fs::read_to_string(&b.path).unwrap()).collect();
        kept.sort();
        assert_eq!(kept, ["new", "old"]);
    }
}

/// The app often has the version in its name.
#[test]
fn an_update_takes_along_the_saves_inside_a_mac_app() {
    let temp = tempfile::tempdir().unwrap();
    let (old, new) = (temp.path().join("old"), temp.path().join("new"));
    let game = |app: &str| format!("{app}/Contents/Resources/autorun/game");
    put(&old.join(game("Title-1.0.app")).join("saves/1-1-LT1.save"), "progress");
    put(&new.join(game("Title-1.1.app")).join("script.rpy"), "");
    carry_install_saves(&old, &new, &Engine::RenPy, temp.path(), "id").unwrap();
    assert_eq!(fs::read_to_string(new.join(game("Title-1.1.app")).join("saves/1-1-LT1.save")).unwrap(), "progress");
    assert!(!new.join("Title-1.0.app").exists());
}

/// An RPG Maker title can have saves in two places, whichever way it was packed. An update that
/// then deletes the old copy must have taken all of them along.
#[test]
fn an_update_takes_along_every_rpg_maker_save() {
    let slot = "file1.rpgsave";
    let engine = Engine::RpgMaker;
    for (old_js, new_js, saves) in [
        ("www/js/rpg_core.js", "www/js/rpg_core.js", &["save"][..]),
        ("www/js/rpg_core.js", "www/js/rpg_core.js", &["www/save", "save"]),
        ("www/js/rpg_core.js", "js/rmmz_core.js", &["www/save", "save"]),
        ("js/rpg_core.js", "www/js/rpg_core.js", &["save"]),
        ("js/rpg_core.js", "js/rpg_core.js", &["www/save"]),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().join("app");
        let lib = ad.join("library");
        let (old, new) = (lib.join("old"), lib.join("new"));
        put(&old.join(old_js), "");
        put(&new.join(new_js), "");
        for folder in saves {
            put(&old.join(folder).join(slot), folder);
        }
        let list = |path: &Path| {
            let ctx = crate::cores::SaveCtx { game_id: "id", game_path: path, sandboxed: true, app_data: Some(&ad) };
            crate::cores::get(engine.clone()).list_slots(&ctx)
        };
        let case = format!("{old_js} to {new_js} with {saves:?}");
        assert_eq!(list(&old).len(), saves.len(), "{case}");

        carry_install_saves(&old, &new, &engine, &ad, "id").unwrap();
        remove_managed_install(&old, Some(&lib), &ad).unwrap();
        let live = list(&new);
        let kept = list_saves(&game_backup_dir(&ad, "id"));
        let mut found: Vec<_> = live.iter().map(|s| &s.file_path).chain(kept.iter().map(|s| &s.path))
            .map(|path| fs::read_to_string(path).unwrap()).collect();
        found.sort();
        let mut wanted = saves.to_vec();
        wanted.sort();
        assert_eq!(found, wanted, "{case}");
        // The game's own folder comes first, so what it used before is what it finds now.
        let main = new.join(new_js).parent().unwrap().with_file_name("save").join(slot);
        if saves.len() > 1 || old_js != new_js {
            assert_eq!(fs::read_to_string(main).unwrap(), saves[0], "{case}");
        }
    }
}

#[test]
fn sandboxed_export_includes_external_slots_and_does_not_replace_with_empty_zip() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let zip = root.join("portable.zip");
    let live = root.join("external");
    put(&live.join("1.save"), "external");
    let count = export_game_progress(root, "id", "Example", "renpy", true, &Places::at("renpy", GameFiles::default().and(&live), vec![live]), &zip).unwrap();
    assert_eq!(count, 1);
    let original = fs::read(&zip).unwrap();
    assert!(export_game_progress(root, "empty", "Empty", "renpy", true, &Places::at("renpy", GameFiles::default(), vec![]), &zip).is_err());
    assert_eq!(fs::read(&zip).unwrap(), original);
    assert!(import_game_progress(root, "id2", "Wrong", "renpy", true, &zip).is_err());
    assert!(import_game_progress(root, "id2", "Example", "unity", true, &zip).is_err());
    assert!(!game_backup_dir(root, "id2").exists());
    import_game_progress(root, "id2", "Example", "renpy", true, &zip).unwrap();
    let backups = list_saves(&game_backup_dir(root, "id2"));
    assert_eq!(backups.len(), 1);
    assert_eq!(fs::read_to_string(&backups[0].path).unwrap(), "external");
}

#[test]
fn failed_import_publishes_no_partial_results() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = root.join("broken.zip");
    let mut archive = zip::ZipWriter::new(fs::File::create(&path).unwrap());
    for (name, data) in [
        (
            "manifest.json",
            r#"{"version":1,"game_id":"id","title":"Example","engine":"renpy","exported_at":"2026"}"#,
        ),
        ("live_saves/0/1.save", "first"),
        ("sandbox/../other.save", "unsafe"),
    ] {
        archive
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(data.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
    assert!(import_game_progress(root, "id", "Example", "renpy", true, &path).is_err());
    assert!(list_saves(&game_backup_dir(root, "id")).is_empty());
}

#[test]
fn history_survives_reopen_and_separates_pinned_device_copies() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = sample_game(&ad, &uuid::Uuid::new_v4().to_string());
    let local = Path::new(&game.path).join("game/saves");
    let remote = ad.join("remote");
    let name = "1-1-LT1.save";
    put(&local.join(name), "mac");
    put(&remote.join(name), "phone");
    put(&local.join("sync").join(name), "mac");
    history::protect(&game, &ad, "Before you played").unwrap();
    history::keep_both(&game,&ad,&remote,"1-1").unwrap();
    assert_eq!(fs::read(local.join(name)).unwrap(),b"mac");
    assert_eq!(fs::read(remote.join(name)).unwrap(),b"phone");
    let listing=serde_json::to_value(history::run(&game,&ad,"list",0,None).unwrap()).unwrap();
    let moments=listing["moments"].as_array().unwrap();
    assert_eq!(moments.len(),3);
    assert!(moments[0]["pinned"].as_bool().unwrap());
    assert!(moments[1]["single"].as_bool().unwrap());
    let id=moments[0]["id"].as_i64().unwrap();
    assert!(history::run(&game,&ad,"restore",id,None).is_err());
    history::run(&game,&ad,"copy",id,Some(0)).unwrap();
    assert_eq!(fs::read(local.join("1-2-LT1.save")).unwrap(),b"phone");
    assert_eq!(fs::read(local.join("sync/1-2-LT1.save")).unwrap(),b"phone");
    history::run(&game,&ad,"undo",0,None).unwrap();
    assert!(!local.join("1-2-LT1.save").exists());
}

#[test]
fn sandbox_seeding_keeps_newer_slots_and_local_progress() {
    let temp=tempfile::tempdir().unwrap();
    let src=temp.path().join("source");
    let dst=temp.path().join("target");
    put(&src.join("persistent"),"foreign");
    put(&src.join("1-1-LT1.save"),"old");
    put(&src.join("quick-1-LT1.save"),"missing");
    put(&dst.join("persistent"),"local");
    put(&dst.join("1-1-LT1.save"),"new");
    assert_eq!(seed_renpy_slots(&both(&src,&dst),&src,&dst).unwrap(),1);
    assert_eq!(fs::read(dst.join("persistent")).unwrap(),b"local");
    assert_eq!(fs::read(dst.join("1-1-LT1.save")).unwrap(),b"new");
}

/// A game controls its save folder, so a link there must not make VNCove read or write elsewhere.
#[test]
#[cfg(unix)]
fn save_copies_never_follow_links() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let (local, remote) = (temp.path().join("local"), temp.path().join("remote"));
    fs::create_dir_all(&local).unwrap();
    fs::create_dir_all(&remote).unwrap();
    let private = temp.path().join("diary.txt");
    fs::write(&private, "mine").unwrap();

    // Out: a "save" that is a link to a private file.
    symlink(&private, local.join("1-1-LT1.save")).unwrap();
    // In: a link waiting where a save will be written.
    symlink(&private, local.join("2-1-LT1.save")).unwrap();
    fs::write(remote.join("2-1-LT1.save"), "from iCloud").unwrap();

    let _ = spark_sync::sync_with_spark(&both(&local, &remote), &local, &remote);
    let _ = move_saves(&local, &temp.path().join("moved"), &temp.path().join("backups"));
    let _ = move_saves(&remote, &local, &temp.path().join("backups"));
    assert_eq!(fs::read_to_string(&private).unwrap(), "mine");
    assert!(!remote.join("1-1-LT1.save").exists(), "a private file was sent to iCloud");
    assert!(!temp.path().join("moved/1-1-LT1.save").exists());
    assert_eq!(fs::read_to_string(remote.join("2-1-LT1.save")).unwrap(), "from iCloud");
}

/// A sandboxed game can replace its own save folder with a link before it quits.
#[test]
#[cfg(unix)]
fn a_save_folder_that_leads_out_is_never_written_or_copied() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let private = root.join("private");
    put(&private.join("diary.json"), "mine");
    let title = |id: &str, engine: &str| {
        let game = Game { engine: engine.into(), sandboxed: true, ..sample_game(root, id) };
        fs::create_dir_all(&game.path).unwrap();
        game
    };

    // One link in the title's folder, one in its sandbox.
    let in_folder = title("maker", "rpgmaker");
    symlink(&private, Path::new(&in_folder.path).join("save")).unwrap();
    let in_sandbox = title("robot", "godot");
    let own = places(&in_sandbox, root).dirs.remove(0);
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    symlink(&private, &own).unwrap();
    // And one further up, with nothing at the end of it yet.
    let above = title("above", "godot");
    let own = places(&above, root).dirs.remove(0);
    fs::create_dir_all(own.ancestors().nth(2).unwrap()).unwrap();
    symlink(&private, own.parent().unwrap()).unwrap();

    for game in [in_folder, in_sandbox, above] {
        let backup = game_backup_dir(root, &game.id).join("20260101000000_planted.json");
        put(&backup, "planted");
        let why = restore_game_save(&backup, &game, root).unwrap_err();
        assert!(why.contains("real folder"), "{why}");
        assert!(check_save_folders(&game, root).is_err(), "{}", game.id);
        assert!(migrate_sandbox_toggle(root, &game, false).is_err(), "{}", game.id);
    }
    assert_eq!(fs::read_dir(&private).unwrap().count(), 1);
    assert!(check_save_folders(&title("honest", "godot"), root).is_ok());
}

/// A game writes its own saves, so a tiny one may claim to hold gigabytes.
#[test]
fn a_save_that_unpacks_to_far_too_much_is_not_read() {
    let temp = tempfile::tempdir().unwrap();
    let files = GameFiles::default().and(temp.path());
    let save = temp.path().join("1-1-LT1.save");
    let mut zip = zip::ZipWriter::new(fs::File::create(&save).unwrap());
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("screenshot.png", options).unwrap();
    std::io::copy(&mut std::io::Read::take(std::io::repeat(0), 65 << 20), &mut zip).unwrap();
    zip.start_file("json", options).unwrap();
    zip.write_all(br#"{"_game_runtime": 90, "x": ""#).unwrap();
    std::io::copy(&mut std::io::Read::take(std::io::repeat(b' '), 65 << 20), &mut zip).unwrap();
    zip.write_all(br#""}"#).unwrap();
    zip.finish().unwrap();
    assert!(spark_sync::extract_screenshot_from_save(&files, &save).is_none());
    assert!(spark_sync::extract_playtime_from_save(&files, &save).is_none());
}

#[test]
fn a_progress_pack_that_unpacks_to_far_too_much_is_refused() {
    let temp = tempfile::tempdir().unwrap();
    let pack = temp.path().join("pack.zip");
    let mut zip = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file("manifest.json", options).unwrap();
    zip.write_all(br#"{"version":1,"game_id":"g","title":"T","engine":"renpy","exported_at":""}"#).unwrap();
    zip.start_file("live_saves/0/1-1-LT1.save", options).unwrap();
    std::io::copy(&mut std::io::Read::take(std::io::repeat(0), 1100 << 20), &mut zip).unwrap();
    zip.finish().unwrap();
    assert!(import_game_progress(temp.path(), "g", "T", "renpy", true, &pack).is_err());
    let left = walkdir::WalkDir::new(game_backup_dir(temp.path(), "g"));
    assert_eq!(left.into_iter().flatten().filter(|e| e.file_type().is_file()).count(), 0);
}
