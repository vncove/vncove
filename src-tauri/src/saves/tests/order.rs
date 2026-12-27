//! Save dates decide what Continue opens, so they must survive restores and stay exact.
use super::*;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A folder of its own, so tests that run side by side never share one.
fn title(ad: &Path) -> Game {
    sample_game(ad, &uuid::Uuid::new_v4().to_string())
}
fn at(ms: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(1_790_000_000_000 + ms)
}
fn save(path: &Path, content: &[u8], ms: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    fs::File::options().write(true).open(path).unwrap().set_modified(at(ms)).unwrap();
}
/// Switch a title that has one save folder on each side.
fn switch_saves(ad: &Path, game: &Game, from: &Path, to: &Path, on: bool) -> Result<usize, String> {
    super::switch_saves(ad, game, &[from.to_path_buf()], &[to.to_path_buf()], on)
}
fn modified(path: &Path) -> SystemTime {
    path.metadata().unwrap().modified().unwrap()
}
fn slots(game: &Game, ad: &Path) -> Vec<SaveSlot> {
    crate::cores::get_by_str(&game.engine).list_slots(&crate::cores::SaveCtx {
        game_id: &game.id,
        game_path: Path::new(&game.path),
        sandboxed: game.sandboxed,
        app_data: Some(ad),
    })
}
/// What Continue opens: the first playable slot in the list.
fn continues_at(game: &Game, ad: &Path) -> String {
    slots(game, ad).into_iter().find(|s| s.kind != "persistent").unwrap().load_slot_id.unwrap()
}
fn oldest_moment(game: &Game, ad: &Path) -> i64 {
    let list = serde_json::to_value(history::run(game, ad, "list", 0, None).unwrap()).unwrap();
    list["moments"].as_array().unwrap().last().unwrap()["id"].as_i64().unwrap()
}

#[test]
fn restore_and_undo_put_back_each_saves_own_time() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = title(&ad);
    let live = Path::new(&game.path).join("game/saves");
    let old = [("1-2-LT1.save", 1_000), ("1-1-LT1.save", 2_000), ("3-1-LT1.save", 2_062)];
    // 1-1 keeps its contents in the second session, but is saved again later.
    let new = [("3-1-LT1.save", 9_000), ("1-2-LT1.save", 9_500), ("1-1-LT1.save", 9_900)];
    for dir in [live.clone(), live.join("sync")] {
        for (name, ms) in old {
            save(&dir.join(name), name.as_bytes(), ms);
        }
        save(&dir.join("persistent"), b"first", 2_500);
    }
    history::protect(&game, &ad, "After you played").unwrap();
    for dir in [live.clone(), live.join("sync")] {
        for (name, ms) in new {
            let content = if name.starts_with("1-1") { name } else { "second" };
            save(&dir.join(name), content.as_bytes(), ms);
        }
        save(&dir.join("persistent"), b"second", 9_950);
    }
    assert_eq!(continues_at(&game, &ad), "1-1");

    let first = oldest_moment(&game, &ad);
    history::run(&game, &ad, "restore", first, None).unwrap();
    for dir in [live.clone(), live.join("sync")] {
        for (name, ms) in old {
            assert_eq!(fs::read(dir.join(name)).unwrap(), name.as_bytes());
            assert_eq!(modified(&dir.join(name)), at(ms), "{name}");
        }
        assert_eq!(modified(&dir.join("persistent")), at(9_950));
    }
    assert_eq!(continues_at(&game, &ad), "3-1");

    history::run(&game, &ad, "progress", first, None).unwrap();
    assert_eq!(modified(&live.join("persistent")), at(2_500));

    history::run(&game, &ad, "undo", 0, None).unwrap();
    history::run(&game, &ad, "undo", 0, None).unwrap();
    for dir in [live.clone(), live.join("sync")] {
        for (name, ms) in new {
            assert_eq!(modified(&dir.join(name)), at(ms), "{name}");
        }
        assert_eq!(modified(&dir.join("persistent")), at(9_950));
    }
    assert_eq!(continues_at(&game, &ad), "1-1");
}

#[test]
fn restore_repairs_times_when_only_the_times_differ() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = title(&ad);
    let live = Path::new(&game.path).join("game/saves");
    save(&live.join("1-1-LT1.save"), b"a", 1_000);
    save(&live.join("1-2-LT1.save"), b"b", 2_000);
    history::protect(&game, &ad, "After you played").unwrap();
    save(&live.join("1-1-LT1.save"), b"a", 3_000);
    let first = oldest_moment(&game, &ad);
    history::run(&game, &ad, "restore", first, None).unwrap();
    assert_eq!(continues_at(&game, &ad), "1-2");
    assert!(history::run(&game, &ad, "restore", first, None).is_err());
}

#[test]
fn saves_in_the_same_second_keep_their_order() {
    let names = ["1-1", "5-1", "7-1", "8-1", "auto-1", "quick-1"];
    for older in names {
        for newer in names.into_iter().filter(|n| *n != older) {
            let temp = tempfile::tempdir().unwrap();
            let ad = temp.path().canonicalize().unwrap();
            let game = title(&ad);
            let live = Path::new(&game.path).join("game/saves");
            save(&live.join(format!("{newer}-LT1.save")), b"b", 162);
            save(&live.join(format!("{older}-LT1.save")), b"a", 100);
            assert_eq!(continues_at(&game, &ad), newer, "{newer} is newer than {older}");
        }
    }
    // The Saves page and the library command sort the text, so its width must not vary.
    let temp = tempfile::tempdir().unwrap();
    save(&temp.path().join("a.save"), b"a", 0);
    save(&temp.path().join("b.save"), b"b", 100);
    let mut stamps: Vec<_> = saves_to_slots("g", &list_saves(temp.path()), true)
        .into_iter()
        .map(|s| (s.slot_name, s.timestamp))
        .collect();
    stamps.sort();
    assert!(stamps[0].1 < stamps[1].1);
    assert_eq!(stamps[0].1.len(), stamps[1].1.len());
    assert!(chrono::DateTime::parse_from_rfc3339(&stamps[1].1).is_ok());
}

/// Ren'Py writes one save to several folders within milliseconds. Which copy landed last
/// says nothing about where the title keeps its saves.
#[test]
fn copies_written_in_the_same_second_still_count_as_a_tie() {
    let temp = tempfile::tempdir().unwrap();
    let game_path = temp.path().join("game");
    let sandbox = temp.path().join("sandbox");
    save(&game_path.join("1.save"), b"a", 100);
    save(&sandbox.join("1.save"), b"a", 162);
    let found: Vec<_> = [&game_path, &sandbox]
        .into_iter()
        .flat_map(|dir| saves_to_slots("g", &list_saves(dir), false))
        .collect();
    let location = latest_save_location(&found, Some(&sandbox), &game_path).unwrap();
    assert_eq!(location.kind, SaveLocationKind::GameFolder);
}

/// Continue opens the newest save, so a copy dated today would open the wrong one.
#[test]
fn switching_the_sandbox_keeps_save_dates() {
    for engine in ["renpy", "rpgmaker"] {
        let temp = tempfile::tempdir().unwrap();
        let (host, sandbox) = (temp.path().join("host"), temp.path().join("sandbox"));
        save(&host.join("1-1-LT1.save"), b"older", 1_000);
        save(&host.join("2-1-LT1.save"), b"newer", 2_250);
        for (from, to) in [(&host, &sandbox), (&sandbox, &temp.path().join("host again"))] {
            let copied = if engine == "renpy" { seed_renpy_slots(&both(from, to), from, to) } else { move_saves(from, to, &temp.path().join("backups")) };
            assert_eq!(copied, Ok(2), "{engine}");
            assert_eq!(modified(&to.join("1-1-LT1.save")), at(1_000), "{engine}");
            assert_eq!(modified(&to.join("2-1-LT1.save")), at(2_250), "{engine}");
        }
    }
}

#[test]
fn opening_a_title_never_replaces_a_slot() {
    let temp = tempfile::tempdir().unwrap();
    let (host, sandbox) = (temp.path().join("host"), temp.path().join("sandbox"));
    save(&host.join("1-1-LT1.save"), b"host", 9_000);
    save(&sandbox.join("1-1-LT1.save"), b"sandbox", 1_000);
    assert_eq!(seed_renpy_slots(&both(&host, &sandbox), &host, &sandbox), Ok(0));
    assert_eq!(fs::read(sandbox.join("1-1-LT1.save")).unwrap(), b"sandbox");
    assert_eq!(modified(&sandbox.join("1-1-LT1.save")), at(1_000));
}

/// Switching a title's sandbox may find a different version of the same save on the other side.
#[test]
fn switching_the_sandbox_uses_the_newer_save_and_keeps_the_older_one() {
    for newer_there in [true, false] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let game = Game { engine: "rpgmaker".into(), sandboxed: false, ..title(&ad) };
        let (from, to) = (ad.join("from"), Path::new(&game.path).join("save"));
        let live = to.join("slot1.sav");
        save(&from.join("slot1.sav"), b"from", if newer_there { 1_000 } else { 9_000 });
        save(&live, b"to", 5_000);
        move_saves(&from, &to, &game_backup_dir(&ad, &game.id)).unwrap();
        let (newest, oldest): (&[u8], &[u8]) = if newer_there { (b"to", b"from") } else { (b"from", b"to") };
        assert_eq!(fs::read(&live).unwrap(), newest, "newer there: {newer_there}");

        let backups = list_saves(&game_backup_dir(&ad, &game.id));
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0].path).unwrap(), oldest);
        restore_game_save(Path::new(&backups[0].path), &game, &ad).unwrap();
        assert_eq!(fs::read(&live).unwrap(), oldest);
    }
}

/// Unity and Godot games often keep each profile or slot in a folder of its own. What the engine
/// itself keeps there, and makes again, stays behind.
#[test]
fn switching_the_sandbox_takes_along_saves_in_folders() {
    for (engine, junk) in [("unity", "Unity/abc/Analytics/values"), ("godot", "shader_cache/a/b.cache")] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let game = Game { engine: engine.into(), sandboxed: false, ..title(&ad) };
        let (from, to) = (Path::new(&game.path).join("saves"), Path::new(&game.path).join("other"));
        save(&from.join("profile1/slot 1/world.es3"), b"in use", 9_000);
        save(&from.join("profile2/save.dat"), b"only here", 1_000);
        save(&from.join("settings.json"), b"top", 1_000);
        save(&from.join(junk), b"cache", 9_000);
        save(&to.join("profile1/slot 1/world.es3"), b"older", 5_000);
        switch_saves(&ad, &game, &from, &to, true).unwrap();
        assert_eq!(fs::read(to.join("profile1/slot 1/world.es3")).unwrap(), b"in use");
        assert_eq!(modified(&to.join("profile1/slot 1/world.es3")), at(9_000));
        assert_eq!(fs::read(to.join("profile2/save.dat")).unwrap(), b"only here");
        assert_eq!(fs::read(to.join("settings.json")).unwrap(), b"top");
        assert!(!to.join(junk).exists(), "{junk}");

        // What it replaced goes back to the folder it was in.
        save(&from.join("profile1/slot 1/world.es3"), b"newest", 20_000);
        save(&to.join("profile1/slot 1/world.es3"), b"replaced", 10_000);
        switch_saves(&ad, &game, &to, &from, false).unwrap();
        let backups = list_saves(&game_backup_dir(&ad, &game.id));
        let of = |content: &[u8]| backups.iter().find(|b| fs::read(&b.path).unwrap() == content).unwrap();
        restore_game_save(Path::new(&of(b"replaced").path), &game, &ad).unwrap();
        assert_eq!(fs::read(from.join("profile1/slot 1/world.es3")).unwrap(), b"replaced");
    }
}

/// Saves that can't be read must not look like no saves at all.
#[test]
#[cfg(unix)]
fn switching_the_sandbox_stops_at_a_folder_it_can_not_read() {
    use std::os::unix::fs::PermissionsExt;
    for engine in ["unity", "godot", "renpy"] {
        for (locked, mode) in [("game/saves", 0o111), ("game/saves/profile", 0o000), ("game", 0o000)] {
            if engine == "renpy" && locked.ends_with("profile") {
                continue;
            }
            let temp = tempfile::tempdir().unwrap();
            let ad = temp.path().canonicalize().unwrap();
            let game = Game { engine: engine.into(), sandboxed: false, ..title(&ad) };
            let (from, to) = (Path::new(&game.path).join("game/saves"), Path::new(&game.path).join("other"));
            save(&from.join("1-1-LT1.save"), b"progress", 1_000);
            save(&from.join("profile/save.dat"), b"progress", 1_000);
            let locked = Path::new(&game.path).join(locked);
            let was = fs::metadata(&locked).unwrap().permissions();
            fs::set_permissions(&locked, fs::Permissions::from_mode(mode)).unwrap();
            let moved = switch_saves(&ad, &game, &from, &to, true);
            fs::set_permissions(&locked, was).unwrap();
            assert!(moved.is_err(), "{engine} {} {moved:?}", locked.display());
        }
        // No folder at all is a title that was never played.
        let temp = tempfile::tempdir().unwrap();
        let game = Game { engine: engine.into(), sandboxed: false, ..title(temp.path()) };
        let missing = Path::new(&game.path).join("game/saves");
        assert_eq!(switch_saves(temp.path(), &game, &missing, &missing.with_file_name("other"), true), Ok(0));
    }
}

/// Saves that are the same on both sides need no backup.
#[test]
fn switching_the_sandbox_back_and_forth_makes_no_backups() {
    let temp = tempfile::tempdir().unwrap();
    let (host, sandbox, backups) = (temp.path().join("host"), temp.path().join("sandbox"), temp.path().join("backups"));
    save(&host.join("slot1.sav"), b"same", 1_000);
    for (from, to) in [(&host, &sandbox), (&sandbox, &host), (&host, &sandbox)] {
        move_saves(from, to, &backups).unwrap();
    }
    assert!(!backups.exists());
}

/// A sandboxed Ren'Py title with the folder it saves in there, and the one it uses without.
fn renpy_places(ad: &Path) -> (Game, PathBuf, PathBuf) {
    let game = Game { sandboxed: false, ..title(ad) };
    let host = Path::new(&game.path).join("game/saves");
    sandbox::ensure_sandbox_dirs(ad, &game.id).unwrap();
    let sandboxed = get_save_dir_for_game(Path::new(&game.path), &Engine::RenPy, true, Some(ad), &game.id);
    fs::create_dir_all(&sandboxed).unwrap();
    (game, host, sandboxed)
}

/// A restore puts back an older date, which must not make it lose to the save it replaced. The
/// two may even have the same date. Ren'Py also opens the copies in `sync`.
#[test]
fn switching_the_sandbox_keeps_a_restored_save() {
    const NAME: &str = "1-1-LT1.save";
    for replaced_at in [9_000, 1_000] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let (game, host, inside) = renpy_places(&ad);
        save(&host.join(NAME), b"chapter 1", 1_000);
        history::protect(&game, &ad, "After you played").unwrap();
        for dir in [&host, &inside, &inside.join("sync")] {
            save(&dir.join(NAME), b"chapter 2", replaced_at);
        }
        history::protect(&game, &ad, "After you played").unwrap();
        history::run(&game, &ad, "restore", oldest_moment(&game, &ad), None).unwrap();
        assert_eq!(fs::read(host.join(NAME)).unwrap(), b"chapter 1");

        switch_saves(&ad, &game, &host, &inside, true).unwrap();
        for dir in [&inside, &inside.join("sync")] {
            assert_eq!(fs::read(dir.join(NAME)).unwrap(), b"chapter 1", "replaced at {replaced_at}");
            assert_eq!(modified(&dir.join(NAME)), at(1_000));
        }
        let backups = list_saves(&game_backup_dir(&ad, &game.id));
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0].path).unwrap(), b"chapter 2");

        // Sync, and the switch back, have to know it was chosen later than its date says.
        let game = Game { sandboxed: true, ..game };
        let known = history::restored(&game, &ad).unwrap();
        assert!(known.contains_key(&inside.join(NAME).canonicalize().unwrap()), "{known:?}");
        save(&host.join(NAME), b"chapter 2", 9_000);
        switch_saves(&ad, &game, &inside, &host, false).unwrap();
        assert_eq!(fs::read(host.join(NAME)).unwrap(), b"chapter 1");
    }
}

/// A restore to before a slot was made removes it. The other side may still have a copy.
#[test]
fn switching_the_sandbox_does_not_bring_back_a_slot_that_a_restore_removed() {
    const NAME: &str = "2-1-LT1.save";
    for (saved_there_later, undone) in [(false, false), (true, false), (false, true)] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let (game, host, inside) = renpy_places(&ad);
        save(&host.join("1-1-LT1.save"), b"chapter 1", 1_000);
        history::protect(&game, &ad, "After you played").unwrap();
        for dir in [&host, &inside, &inside.join("sync")] {
            save(&dir.join(NAME), b"chapter 2", 9_000);
        }
        save(&inside.join("3-1-LT1.save"), b"never seen here", 500);
        history::protect(&game, &ad, "After you played").unwrap();
        history::run(&game, &ad, "restore", oldest_moment(&game, &ad), None).unwrap();
        assert!(!host.join(NAME).exists());
        if saved_there_later {
            let later = SystemTime::now() + Duration::from_secs(60);
            fs::File::options().write(true).open(inside.join(NAME)).unwrap().set_modified(later).unwrap();
        }
        if undone {
            history::run(&game, &ad, "undo", 0, None).unwrap();
        }

        switch_saves(&ad, &game, &host, &inside, true).unwrap();
        let stays = saved_there_later || undone;
        assert_eq!(inside.join(NAME).exists(), stays, "saved there later: {saved_there_later}, undone: {undone}");
        assert_eq!(inside.join("sync").join(NAME).exists(), stays);
        assert!(inside.join("3-1-LT1.save").exists() && inside.join("1-1-LT1.save").exists());
        // The reader can still get it back.
        let backups = list_saves(&game_backup_dir(&ad, &game.id));
        assert_eq!(backups.len(), usize::from(!stays), "saved there later: {saved_there_later}, undone: {undone}");
        assert!(backups.iter().all(|backup| fs::read(&backup.path).unwrap() == b"chapter 2"));

        switch_saves(&ad, &game, &inside, &host, false).unwrap();
        assert_eq!(host.join(NAME).exists(), stays, "and back");
    }
}

/// With nothing to tell two different saves apart, the one in use until now stays in use.
#[test]
fn switching_the_sandbox_with_equal_dates_keeps_the_save_in_use() {
    let temp = tempfile::tempdir().unwrap();
    let (from, to, backups) = (temp.path().join("from"), temp.path().join("to"), temp.path().join("backups"));
    save(&from.join("slot1.sav"), b"in use", 1_000);
    save(&to.join("slot1.sav"), b"left behind", 1_000);
    move_saves(&from, &to, &backups).unwrap();
    assert_eq!(fs::read(to.join("slot1.sav")).unwrap(), b"in use");
    assert_eq!(list_saves(&backups).iter().map(|s| fs::read(&s.path).unwrap()).collect::<Vec<_>>(), [b"left behind"]);
}

/// The same save can have been saved again on one side. Continue goes by the later date.
#[test]
fn switching_the_sandbox_gives_equal_saves_the_later_date() {
    for (there, here) in [(1_000, 9_000), (9_000, 1_000)] {
        let temp = tempfile::tempdir().unwrap();
        let (from, to) = (temp.path().join("from"), temp.path().join("to"));
        save(&from.join("1-1-LT1.save"), b"same", here);
        save(&from.join("2-1-LT1.save"), b"other", 5_000);
        save(&to.join("1-1-LT1.save"), b"same", there);
        move_saves(&from, &to, &temp.path().join("backups")).unwrap();
        assert_eq!(modified(&to.join("1-1-LT1.save")), at(9_000));
    }
}

/// A restored save goes to Spark with the time it was restored. With its own, older date,
/// another computer that still has the replaced copy would put that one back.
#[test]
fn another_computer_receives_a_restored_save_instead_of_undoing_it() {
    use spark_sync::{sync_with_spark, sync_with_spark_after_restore, Restored};
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (here, spark, other) = (ad.join("here"), ad.join("spark"), ad.join("other"));
    let name = "1-1-LT1.save";
    for already_there in [true, false] {
        save(&here.join(name), b"restored", 1_000);
        save(&other.join(name), b"replaced", 90_000);
        save(&spark.join(name), b"replaced", 90_000);
        if !already_there {
            fs::remove_file(spark.join(name)).unwrap();
        }
        let restored = Restored::from([(here.join(name), at(120_500))]);
        sync_with_spark_after_restore(&both(&here, &spark), &here, &spark, &restored).unwrap();
        assert_eq!(modified(&here.join(name)), at(1_000));
        sync_with_spark(&both(&other, &spark), &other, &spark).unwrap();
        assert_eq!(fs::read(other.join(name)).unwrap(), b"restored", "{already_there}");
        assert_eq!(fs::read(spark.join(name)).unwrap(), b"restored", "{already_there}");
    }
}

/// Spark may already hold what was restored, such as when the reader undoes a restore. Its date has
/// to become the later one all the same, but never an earlier one.
#[test]
fn a_restored_save_that_spark_already_has_counts_as_the_latest_choice() {
    use spark_sync::{sync_with_spark, sync_with_spark_after_restore, Restored};
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (here, spark, other) = (ad.join("here"), ad.join("spark"), ad.join("other"));
    let name = "1-1-LT1.save";
    let restored = Restored::from([(here.join(name), at(120_500))]);
    save(&here.join(name), b"restored", 1_000);
    save(&spark.join(name), b"restored", 1_000);
    save(&other.join(name), b"replaced", 90_000);
    sync_with_spark_after_restore(&both(&here, &spark), &here, &spark, &restored).unwrap();
    sync_with_spark(&both(&other, &spark), &other, &spark).unwrap();
    assert_eq!(fs::read(other.join(name)).unwrap(), b"restored");
    assert_eq!(fs::read(spark.join(name)).unwrap(), b"restored");
    assert_eq!(modified(&here.join(name)), at(1_000));

    save(&spark.join(name), b"restored", 500_000);
    sync_with_spark_after_restore(&both(&here, &spark), &here, &spark, &restored).unwrap();
    assert_eq!(modified(&spark.join(name)), at(500_000));
}

/// What the reader picks in Compare & sync is a choice made now, whatever the save's own date.
#[test]
fn a_version_picked_by_hand_is_not_undone() {
    use spark_sync::{choose_version, sync_title_with_spark, sync_with_spark};
    let name = "1-1-LT1.save";
    for action in ["push_local", "pull_spark"] {
        for already_equal in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let ad = temp.path().canonicalize().unwrap();
            let (here, in_tree, spark, other) = (ad.join("here"), ad.join("in_tree"), ad.join("spark"), ad.join("other"));
            let (chosen, unwanted): (&[u8], &[u8]) = (b"chosen", b"unwanted");
            let pushes = action == "push_local";
            save(&here.join(name), if pushes || already_equal { chosen } else { unwanted }, if pushes { 1_000 } else { 90_000 });
            save(&here.join("sync").join(name), if pushes { chosen } else { unwanted }, if pushes { 1_000 } else { 90_000 });
            save(&in_tree.join(name), if pushes { chosen } else { unwanted }, if pushes { 1_000 } else { 90_000 });
            save(&spark.join(name), if pushes && !already_equal { unwanted } else { chosen }, if pushes && !already_equal { 90_000 } else { 1_000 });
            save(&other.join(name), unwanted, 90_000);

            let dirs = [here.clone(), in_tree.clone()];
            let files = both(&here, &in_tree).and(&spark);
            let (_, picked) = choose_version(&files, &dirs, &spark, "1-1", action).unwrap();
            // Ren'Py opens the newest copy, in any of these.
            for dir in [&here, &here.join("sync"), &in_tree] {
                assert_eq!(fs::read(dir.join(name)).unwrap(), chosen, "{action} {already_equal} {}", dir.display());
                assert_eq!(picked.contains_key(&dir.join(name)), !pushes);
            }
            // Its own date stays, so Continue still opens the save that was played last.
            assert_eq!(modified(&here.join(name)), at(if already_equal && !pushes { 90_000 } else { 1_000 }));

            sync_with_spark(&both(&other, &spark), &other, &spark).unwrap();
            sync_title_with_spark(&files, &here, Some(&in_tree), &spark, &picked).unwrap();
            for dir in [&here, &in_tree, &spark, &other] {
                assert_eq!(fs::read(dir.join(name)).unwrap(), chosen, "{action} {already_equal} {}", dir.display());
            }
        }
    }
}

/// The game may have written its newest save only to its own folder. If that can't be brought to
/// the main one, sync would send an old save and call it done.
#[test]
#[cfg(unix)]
fn sync_says_when_a_folder_could_not_be_updated() {
    use spark_sync::{sync_title_with_spark, Restored};
    use std::os::unix::fs::PermissionsExt;
    let name = "1-1-LT1.save";
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (main, in_tree, spark) = (ad.join("main"), ad.join("in_tree"), ad.join("spark"));
    let files = both(&main, &in_tree).and(&spark);
    let sync = |locked: &Path| {
        fs::set_permissions(locked, fs::Permissions::from_mode(0o555)).unwrap();
        let result = sync_title_with_spark(&files, &main, Some(&in_tree), &spark, &Restored::new());
        fs::set_permissions(locked, fs::Permissions::from_mode(0o755)).unwrap();
        result.map(|r| r.message)
    };
    save(&main.join(name), b"old", 1_000);
    save(&spark.join(name), b"old", 1_000);
    save(&in_tree.join(name), b"latest", 9_000);
    let failed = sync(&main).unwrap_err();
    assert!(failed.contains(&*main.to_string_lossy()), "{failed}");
    assert_eq!(fs::read(spark.join(name)).unwrap(), b"old");

    // The other way round Spark still gets the newest save, and the reader hears of the rest.
    save(&main.join(name), b"newest", 20_000);
    let message = sync(&in_tree).unwrap();
    assert_eq!(fs::read(spark.join(name)).unwrap(), b"newest");
    assert!(message.contains(&*in_tree.to_string_lossy()), "{message}");
}

/// A date is part of the save, so sync brings it along.
#[test]
fn a_synced_save_keeps_its_date() {
    let temp = tempfile::tempdir().unwrap();
    let (here, spark) = (temp.path().join("here"), temp.path().join("spark"));
    save(&here.join("1-1-LT1.save"), b"mine", 1_000);
    save(&spark.join("2-1-LT1.save"), b"phone", 2_000);
    spark_sync::sync_with_spark(&both(&here, &spark), &here, &spark).unwrap();
    assert_eq!(modified(&spark.join("1-1-LT1.save")), at(1_000));
    assert_eq!(modified(&here.join("2-1-LT1.save")), at(2_000));
}

/// The dates a restore puts back are older than the copy it replaced, which Spark may hold.
#[test]
fn sync_keeps_a_restored_save_until_the_other_device_saves_again() {
    use spark_sync::{diff_save_slots, sync_with_spark_after_restore};
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = title(&ad);
    let live = Path::new(&game.path).join("game/saves");
    let remote = ad.join("spark");
    let (local, cloud) = (live.join("1-1-LT1.save"), remote.join("1-1-LT1.save"));
    let sync = || {
        let restored = history::restored(&game, &ad).unwrap();
        let status = diff_save_slots(&both(&live, &remote), &slots(&game, &ad), &remote, "g", None, &restored)[0].status.clone();
        sync_with_spark_after_restore(&both(&live, &remote), &live, &remote, &restored).unwrap();
        status
    };
    save(&local, b"first", 1_000);
    history::protect(&game, &ad, "After you played").unwrap();
    save(&local, b"second", 90_000);
    save(&cloud, b"second", 90_000);
    let first = oldest_moment(&game, &ad);
    history::run(&game, &ad, "restore", first, None).unwrap();
    assert_eq!(modified(&local), at(1_000));
    assert_eq!(sync(), "local_newer");
    assert_eq!(fs::read(&cloud).unwrap(), b"first");

    // Undo in the same second puts back an older date than the copy just uploaded; stamp
    // `cloud` with the current upload time (as cross-volume copies and cloud drives do, since
    // APFS same-volume `fs::copy` clones the source mtime) so undo lands in the same second
    // with sub-second precision on both sides.
    let mut uploaded_at = SystemTime::now();
    if uploaded_at
        .duration_since(UNIX_EPOCH)
        .is_ok_and(|d| d.subsec_nanos() == 0)
    {
        uploaded_at -= Duration::from_millis(1);
    }
    fs::File::options()
        .write(true)
        .open(&cloud)
        .unwrap()
        .set_modified(uploaded_at)
        .unwrap();
    history::run(&game, &ad, "undo", 0, None).unwrap();
    assert_eq!(modified(&local), at(90_000));
    assert!(modified(&cloud) > modified(&local));
    assert_eq!(sync(), "local_newer");
    assert_eq!(fs::read(&cloud).unwrap(), b"second");

    // A later save on the other device still wins even while the restore record is active.
    assert!(!history::restored(&game, &ad).unwrap().is_empty());
    fs::write(&cloud, b"phone").unwrap();
    let later = SystemTime::now() + Duration::from_secs(60);
    fs::File::options().write(true).open(&cloud).unwrap().set_modified(later).unwrap();
    assert_eq!(sync(), "spark_newer");
    assert_eq!(fs::read(&local).unwrap(), b"phone");

    // Once a restored slot is saved again, the old restore record no longer counts.
    history::run(&game, &ad, "restore", first, None).unwrap();
    assert!(!history::restored(&game, &ad).unwrap().is_empty());
    save(&cloud, b"other", 90_000);
    save(&local, b"played", 2_000);
    assert!(history::restored(&game, &ad).unwrap().is_empty());
    assert_eq!(sync(), "spark_newer");
    assert_eq!(fs::read(&local).unwrap(), b"other");
}

#[test]
fn sync_and_diff_compare_subsecond_times_and_conflict_on_coarse_drives() {
    use spark_sync::{diff_save_slots, sync_with_spark_after_restore, Restored};

    let base_secs = 1_790_000_100u64; // even second
    let t = |secs_off: u64, ms: u64| {
        UNIX_EPOCH + Duration::from_secs(base_secs + secs_off) + Duration::from_millis(ms)
    };
    let check = |local_t: SystemTime,
                 remote_t: SystemTime,
                 want_status: &str,
                 want_bytes: Option<&[u8]>| {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let game = title(&ad);
        let live = Path::new(&game.path).join("game/saves");
        let remote = ad.join("spark");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&remote).unwrap();
        let local_file = live.join("1-1-LT1.save");
        let remote_file = remote.join("1-1-LT1.save");
        let put = |p: &Path, bytes: &[u8], mtime: SystemTime| {
            fs::write(p, bytes).unwrap();
            fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        };
        put(&local_file, b"local", local_t);
        put(&remote_file, b"remote", remote_t);

        let restored = Restored::new();
        let diff = &diff_save_slots(&both(&live, &remote), &slots(&game, &ad), &remote, "g", None, &restored)[0];
        assert_eq!(
            diff.status, want_status,
            "local={local_t:?} remote={remote_t:?}"
        );

        let res = sync_with_spark_after_restore(&both(&live, &remote), &live, &remote, &restored).unwrap();
        match want_bytes {
            None => {
                assert_eq!(res.unresolved, 1, "local={local_t:?} remote={remote_t:?}");
                assert_eq!(fs::read(&local_file).unwrap(), b"local");
                assert_eq!(fs::read(&remote_file).unwrap(), b"remote");
            }
            Some(expected) => {
                assert_eq!(res.unresolved, 0, "local={local_t:?} remote={remote_t:?}");
                assert_eq!(fs::read(&local_file).unwrap(), expected);
                assert_eq!(fs::read(&remote_file).unwrap(), expected);
            }
        }
    };

    // Both sides have sub-second precision: exact order within the same second.
    check(t(0, 200), t(0, 100), "local_newer", Some(b"local"));
    check(t(0, 100), t(0, 200), "spark_newer", Some(b"remote"));

    // 1-second drive (odd whole second: [101, 102)) vs sub-second inside that second -> conflict.
    check(t(1, 500), t(1, 0), "conflict", None);
    check(t(1, 0), t(1, 500), "conflict", None);

    // 2-second FAT drive (even whole second: [100, 102)) vs sub-second or 1s inside [100, 102) -> conflict.
    check(t(1, 500), t(0, 0), "conflict", None);
    check(t(0, 0), t(1, 500), "conflict", None);
    check(t(1, 0), t(0, 0), "conflict", None);
    check(t(0, 0), t(1, 0), "conflict", None);

    // Clearly ordered past the coarse drive window: no false conflict.
    check(t(2, 100), t(0, 0), "local_newer", Some(b"local"));
    check(t(2, 0), t(0, 0), "local_newer", Some(b"local"));
    check(t(2, 0), t(1, 0), "local_newer", Some(b"local"));
    check(t(0, 900), t(1, 0), "spark_newer", Some(b"remote"));

    // Restored-time vs remote mtime in the same second: exact when remote has sub-second
    // precision, conflict when remote may come from a 1s or 2s drive.
    let check_restored = |restored_t: SystemTime,
                          remote_t: SystemTime,
                          want_status: &str,
                          want_bytes: Option<&[u8]>| {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let game = title(&ad);
        let live = Path::new(&game.path).join("game/saves");
        let remote = ad.join("spark");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(&remote).unwrap();
        let local_file = live.join("1-1-LT1.save");
        let remote_file = remote.join("1-1-LT1.save");
        let put = |p: &Path, bytes: &[u8], mtime: SystemTime| {
            fs::write(p, bytes).unwrap();
            fs::File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        };
        put(&local_file, b"restored", at(1_000));
        put(&remote_file, b"remote", remote_t);

        let mut restored = Restored::new();
        restored.insert(local_file.canonicalize().unwrap(), restored_t);
        let diff = &diff_save_slots(&both(&live, &remote), &slots(&game, &ad), &remote, "g", None, &restored)[0];
        assert_eq!(
            diff.status, want_status,
            "restored={restored_t:?} remote={remote_t:?}"
        );

        let res = sync_with_spark_after_restore(&both(&live, &remote), &live, &remote, &restored).unwrap();
        match want_bytes {
            None => {
                assert_eq!(
                    res.unresolved, 1,
                    "restored={restored_t:?} remote={remote_t:?}"
                );
                assert_eq!(fs::read(&local_file).unwrap(), b"restored");
                assert_eq!(fs::read(&remote_file).unwrap(), b"remote");
            }
            Some(expected) => {
                assert_eq!(
                    res.unresolved, 0,
                    "restored={restored_t:?} remote={remote_t:?}"
                );
                assert_eq!(fs::read(&local_file).unwrap(), expected);
                assert_eq!(fs::read(&remote_file).unwrap(), expected);
            }
        }
    };

    check_restored(t(0, 200), t(0, 100), "local_newer", Some(b"restored"));
    check_restored(t(0, 200), t(0, 300), "spark_newer", Some(b"remote"));
    check_restored(t(1, 200), t(1, 0), "conflict", None);
    check_restored(t(1, 200), t(0, 0), "conflict", None);
    check_restored(t(2, 200), t(0, 0), "local_newer", Some(b"restored"));
}

const KILL_ROOT: &str = "VNCOVE_TEST_KILLED_RESTORE";
const KILL_ID: &str = "VNCOVE_TEST_KILLED_TITLE";

/// Runs in a child process that the next test kills.
#[test]
#[ignore = "started by a_killed_restore_leaves_nothing_behind"]
fn killed_restore_child() {
    let ad = PathBuf::from(std::env::var_os(KILL_ROOT).unwrap());
    let game = sample_game(&ad, &std::env::var(KILL_ID).unwrap());
    let first = oldest_moment(&game, &ad);
    loop {
        history::run(&game, &ad, "restore", first, None).unwrap();
        history::run(&game, &ad, "undo", 0, None).unwrap();
    }
}

#[test]
fn a_killed_restore_leaves_nothing_behind() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = title(&ad);
    let live = Path::new(&game.path).join("game/saves");
    let names: Vec<_> = (1..=12).map(|n| format!("{n}-1-LT1.save")).collect();
    for name in &names {
        save(&live.join(name), &vec![b'a'; 400_000], 1_000);
    }
    history::protect(&game, &ad, "After you played").unwrap();
    for name in &names {
        save(&live.join(name), &vec![b'b'; 400_000], 2_000);
    }
    // Files that only look like leftovers belong to someone else.
    save(&live.join(".tmpAbC123"), b"other app", 0);
    save(&live.join(".vncove-restore-0123456789abcdef0123456789abcdef.tmp"), b"look-alike", 0);

    let listing = |dir: &Path| -> std::collections::BTreeSet<String> {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    let expected = listing(&live);
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "saves::tests::order::killed_restore_child", "--ignored"])
        .env(KILL_ROOT, &ad)
        .env(KILL_ID, &game.id)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    // Killing between two files leaves none, so repeat until the kill lands mid-restore.
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while listing(&live).len() < expected.len() + 3 {
        assert!(std::time::Instant::now() < deadline, "the restore never started");
        assert!(child.try_wait().unwrap().is_none(), "the child stopped early");
    }
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(listing(&live).len() > expected.len(), "the kill missed the restore");

    history::run(&game, &ad, "list", 0, None).unwrap();
    assert_eq!(listing(&live), expected);
    assert_eq!(fs::read(live.join(".tmpAbC123")).unwrap(), b"other app");
    for name in &names {
        let data = fs::read(live.join(name)).unwrap();
        assert!(data.len() == 400_000 && data.iter().all(|b| *b == data[0]));
    }
}

#[test]
fn leftover_cleanup_ignores_live_saves_malformed_names_and_symlinks() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let game = title(&ad);
    let live = Path::new(&game.path).join("game/saves");
    let slot_file = live.join("1-1-LT1.save");
    let persistent = live.join("persistent");
    let uppercase = live.join(".vncove-restore-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA.tmp");
    let wrong_len = live.join(".vncove-restore-0123456789abcdef.tmp");
    let valid_leftover = live.join(".vncove-restore-0123456789abcdef0123456789abcdef.tmp");

    save(&slot_file, b"live slot", 1_000);
    save(&persistent, b"live progress", 1_000);
    save(&uppercase, b"wrong case", 1_000);
    save(&wrong_len, b"too short", 1_000);
    save(&valid_leftover, b"real leftover", 1_000);

    // Initialize the history database first so we can tamper with the `staged` table directly.
    history::protect(&game, &ad, "After you played").unwrap();

    #[cfg(unix)]
    let symlink_leftover = {
        let link = live.join(".vncove-restore-fedcba9876543210fedcba9876543210.tmp");
        std::os::unix::fs::symlink(&slot_file, &link).unwrap();
        link
    };

    let db_path = ad.join("save_history").join(&game.id).join("sandbox.sqlite");
    let conn = rusqlite::Connection::open(&db_path).unwrap();
    for path in [&slot_file, &persistent, &uppercase, &wrong_len, &valid_leftover] {
        conn.execute("INSERT INTO staged(path) VALUES(?)", [path.to_str().unwrap()])
            .unwrap();
    }
    #[cfg(unix)]
    conn.execute(
        "INSERT INTO staged(path) VALUES(?)",
        [symlink_leftover.to_str().unwrap()],
    )
    .unwrap();
    drop(conn);

    history::run(&game, &ad, "list", 0, None).unwrap();

    assert_eq!(fs::read(&slot_file).unwrap(), b"live slot");
    assert_eq!(fs::read(&persistent).unwrap(), b"live progress");
    assert_eq!(fs::read(&uppercase).unwrap(), b"wrong case");
    assert_eq!(fs::read(&wrong_len).unwrap(), b"too short");
    assert!(!valid_leftover.exists(), "genuine staged leftover should be removed");
    #[cfg(unix)]
    {
        assert!(
            fs::symlink_metadata(&symlink_leftover)
                .unwrap()
                .file_type()
                .is_symlink(),
            "symlink should not be removed"
        );
        assert_eq!(fs::read(&slot_file).unwrap(), b"live slot");
    }
}

#[test]
fn sync_all_protects_restored_saves_in_either_local_or_in_tree_folder() {
    use spark_sync::{sync_title_with_spark, Restored};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let now_secs = chrono::Utc::now().timestamp();
    let pre_restore = UNIX_EPOCH + Duration::from_secs((now_secs - 60) as u64);
    let post_restore = UNIX_EPOCH + Duration::from_secs((now_secs - 5) as u64);
    let restore_at = UNIX_EPOCH + Duration::from_secs((now_secs - 10) as u64);

    let write_at = |path: &Path, data: &[u8], mtime: SystemTime| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    };

    // Case 1: Save was restored into the primary local folder while in-tree and Spark still
    // hold the pre-restore save with a newer modification time.
    let local1 = root.join("case1/local");
    let in_tree1 = root.join("case1/in_tree");
    let remote1 = root.join("case1/spark");
    write_at(&local1.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&in_tree1.join("1-1-LT1.save"), b"stale", pre_restore);
    write_at(&remote1.join("1-1-LT1.save"), b"stale", pre_restore);
    let mut restored1 = Restored::new();
    restored1.insert(local1.join("1-1-LT1.save"), restore_at);

    sync_title_with_spark(&both(&local1, &in_tree1).and(&remote1), &local1, Some(&in_tree1), &remote1, &restored1).unwrap();
    assert_eq!(fs::read(local1.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(fs::read(in_tree1.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(fs::read(remote1.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(modified(&in_tree1.join("1-1-LT1.save")), at(1_000));

    // Case 2: Save was restored into the in-tree folder while local and Spark hold the stale save.
    let local2 = root.join("case2/local");
    let in_tree2 = root.join("case2/in_tree");
    let remote2 = root.join("case2/spark");
    write_at(&local2.join("1-1-LT1.save"), b"stale", pre_restore);
    write_at(&in_tree2.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&remote2.join("1-1-LT1.save"), b"stale", pre_restore);
    let mut restored2 = Restored::new();
    restored2.insert(in_tree2.join("1-1-LT1.save"), restore_at);

    sync_title_with_spark(&both(&local2, &in_tree2).and(&remote2), &local2, Some(&in_tree2), &remote2, &restored2).unwrap();
    assert_eq!(fs::read(local2.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(fs::read(in_tree2.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(fs::read(remote2.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(modified(&local2.join("1-1-LT1.save")), at(1_000));

    // Case 3: Save was restored into the in-tree folder, and the other device saved even later
    // (after the restore, but still before the current sync time). The newer remote save must win
    // in all three folders rather than being overwritten by a freshly stamped local mirror copy.
    let local3 = root.join("case3/local");
    let in_tree3 = root.join("case3/in_tree");
    let remote3 = root.join("case3/spark");
    write_at(&local3.join("1-1-LT1.save"), b"stale", pre_restore);
    write_at(&in_tree3.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&remote3.join("1-1-LT1.save"), b"phone", post_restore);
    let mut restored3 = Restored::new();
    restored3.insert(in_tree3.join("1-1-LT1.save"), restore_at);

    sync_title_with_spark(&both(&local3, &in_tree3).and(&remote3), &local3, Some(&in_tree3), &remote3, &restored3).unwrap();
    assert_eq!(fs::read(local3.join("1-1-LT1.save")).unwrap(), b"phone");
    assert_eq!(fs::read(in_tree3.join("1-1-LT1.save")).unwrap(), b"phone");
    assert_eq!(fs::read(remote3.join("1-1-LT1.save")).unwrap(), b"phone");

    // Case 4: Save was restored only into in-tree (not yet present in local_dir), while Spark
    // has the older stale copy.
    let local4 = root.join("case4/local");
    let in_tree4 = root.join("case4/in_tree");
    let remote4 = root.join("case4/spark");
    fs::create_dir_all(&local4).unwrap();
    write_at(&in_tree4.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&remote4.join("1-1-LT1.save"), b"stale", pre_restore);
    let mut restored4 = Restored::new();
    restored4.insert(in_tree4.join("1-1-LT1.save"), restore_at);

    sync_title_with_spark(&both(&local4, &in_tree4).and(&remote4), &local4, Some(&in_tree4), &remote4, &restored4).unwrap();
    assert_eq!(fs::read(local4.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(fs::read(in_tree4.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(fs::read(remote4.join("1-1-LT1.save")).unwrap(), b"restored");
    assert_eq!(modified(&local4.join("1-1-LT1.save")), at(1_000));
}

#[test]
fn sync_all_propagates_restored_time_when_local_and_in_tree_bytes_already_match() {
    use spark_sync::{sync_title_with_spark, Restored};

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let now_secs = chrono::Utc::now().timestamp();
    let earlier_restore = UNIX_EPOCH + Duration::from_secs((now_secs - 90) as u64);
    let pre_restore = UNIX_EPOCH + Duration::from_secs((now_secs - 60) as u64);
    let restore_at = UNIX_EPOCH + Duration::from_secs((now_secs - 10) as u64);

    let write_at = |path: &Path, data: &[u8], mtime: SystemTime| {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(mtime)
            .unwrap();
    };

    // Case A: local_dir already has identical bytes/mtime with no restored record;
    // only in_tree_dir has the restore record.
    let local_a = root.join("same_a/local");
    let in_tree_a = root.join("same_a/in_tree");
    let remote_a = root.join("same_a/spark");
    write_at(&local_a.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&in_tree_a.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&remote_a.join("1-1-LT1.save"), b"stale", pre_restore);
    let mut restored_a = Restored::new();
    restored_a.insert(in_tree_a.join("1-1-LT1.save"), restore_at);

    sync_title_with_spark(&both(&local_a, &in_tree_a).and(&remote_a), &local_a, Some(&in_tree_a), &remote_a, &restored_a).unwrap();
    assert_eq!(
        fs::read(local_a.join("1-1-LT1.save")).unwrap(),
        b"restored"
    );
    assert_eq!(
        fs::read(in_tree_a.join("1-1-LT1.save")).unwrap(),
        b"restored"
    );
    assert_eq!(
        fs::read(remote_a.join("1-1-LT1.save")).unwrap(),
        b"restored"
    );

    // Case B: local_dir has an older restored timestamp than in_tree_dir while bytes match.
    let local_b = root.join("same_b/local");
    let in_tree_b = root.join("same_b/in_tree");
    let remote_b = root.join("same_b/spark");
    write_at(&local_b.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&in_tree_b.join("1-1-LT1.save"), b"restored", at(1_000));
    write_at(&remote_b.join("1-1-LT1.save"), b"stale", pre_restore);
    let mut restored_b = Restored::new();
    restored_b.insert(local_b.join("1-1-LT1.save"), earlier_restore);
    restored_b.insert(in_tree_b.join("1-1-LT1.save"), restore_at);

    sync_title_with_spark(&both(&local_b, &in_tree_b).and(&remote_b), &local_b, Some(&in_tree_b), &remote_b, &restored_b).unwrap();
    assert_eq!(
        fs::read(local_b.join("1-1-LT1.save")).unwrap(),
        b"restored"
    );
    assert_eq!(
        fs::read(in_tree_b.join("1-1-LT1.save")).unwrap(),
        b"restored"
    );
    assert_eq!(
        fs::read(remote_b.join("1-1-LT1.save")).unwrap(),
        b"restored"
    );
}

/// A move can fail halfway, and the reader may play and restore before VNCove tries again.
#[test]
fn trying_a_move_again_respects_what_the_reader_did_since() {
    let temp = tempfile::tempdir().unwrap();
    let ad = temp.path().canonicalize().unwrap();
    let (game, host, inside) = renpy_places(&ad);
    let sandboxed = Game { sandboxed: true, ..game.clone() };
    let slot = |dir: &Path, n: u32| dir.join(format!("{n}-1-LT1.save"));
    save(&slot(&host, 1), b"first", 100);
    save(&slot(&inside, 1), b"first", 100);
    history::protect(&sandboxed, &ad, "earlier").unwrap();
    save(&slot(&inside, 2), b"second", 200);
    save(&slot(&inside, 3), b"played inside", 400);
    // Back to when only the first slot was there.
    history::run(&sandboxed, &ad, "restore", oldest_moment(&sandboxed, &ad), None).unwrap();
    assert!(!slot(&inside, 2).exists());
    // What the first try left behind.
    save(&slot(&host, 2), b"second", 200);
    save(&slot(&host, 3), b"never copied", 300);

    let again = || switch_saves(&ad, &game, &host, &inside, true).unwrap();
    again();
    assert_eq!(fs::read(slot(&inside, 1)).unwrap(), b"first");
    for n in [2, 3] {
        assert!(!slot(&inside, n).exists(), "slot {n} came back");
    }
    // One that the sandbox never held can still be found there.
    again();
    let kept = || list_saves(&game_backup_dir(&ad, &game.id)).iter().map(|b| fs::read_to_string(&b.path).unwrap()).collect::<Vec<_>>();
    assert_eq!(kept().iter().filter(|text| *text == "never copied").count(), 1, "{:?}", kept());

    // But a save from after the restore is the later choice.
    let later = SystemTime::now() + Duration::from_secs(60);
    save(&slot(&host, 2), b"played outside since", 0);
    fs::File::options().write(true).open(slot(&host, 2)).unwrap().set_modified(later).unwrap();
    again();
    assert_eq!(fs::read(slot(&inside, 2)).unwrap(), b"played outside since");
}

/// Spark may still have a slot that a restore removed here.
#[test]
fn sync_does_not_bring_back_a_removed_slot_unasked() {
    for moved in [false, true] {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let (mut game, host, inside) = renpy_places(&ad);
        let spark = ad.join("spark");
        let (first, second) = ("1-1-LT1.save", "2-1-LT1.save");
        save(&host.join(first), b"first", 100);
        history::protect(&game, &ad, "earlier").unwrap();
        save(&host.join(second), b"second", 200);
        save(&spark.join(second), b"second", 200);
        history::run(&game, &ad, "restore", oldest_moment(&game, &ad), None).unwrap();
        // The removal still counts after a switch, though nothing is left to move.
        if moved {
            super::switch_saves(&ad, &game, std::slice::from_ref(&host), std::slice::from_ref(&inside), true).unwrap();
            game.sandboxed = true;
        }
        let sync = || {
            let places = places(&game, &ad);
            let removed = history::removed(&game, &ad).unwrap();
            spark_sync::sync_title(&places.files, &places.dirs, &spark, &Restored::new(), &removed).unwrap()
        };
        let main = if moved { &inside } else { &host };
        let result = sync();
        assert!(!main.join(second).exists(), "moved: {moved}");
        assert_eq!((result.pulled, result.held_back), (0, 1), "moved: {moved}");
        assert!(result.message.contains("Compare & sync"), "{}", result.message);
        assert_eq!(fs::read(spark.join(second)).unwrap(), b"second", "it stays there");

        // Played on the other device since.
        save(&spark.join(second), b"played since", 0);
        let later = SystemTime::now() + Duration::from_secs(60);
        fs::File::options().write(true).open(spark.join(second)).unwrap().set_modified(later).unwrap();
        assert_eq!((sync().pulled, sync().held_back), (1, 0));
        assert_eq!(fs::read(main.join(second)).unwrap(), b"played since");
    }
}

/// The dates decide what Continue opens and what sync sends, so one that can't be set is no detail.
#[test]
#[cfg(unix)]
fn a_date_that_can_not_be_set_is_set_another_way_or_reported() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |path: &Path, mode| fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    let name = "1-1-LT1.save";
    for locked_folder in [false, true] {
        let case = format!("locked folder: {locked_folder}");
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let (game, host, inside) = renpy_places(&ad);
        let there = |dir: &Path| {
            save(&dir.join(name), b"same", 1_000);
            mode(&dir.join(name), 0o444);
            if locked_folder {
                mode(dir, 0o555);
            }
        };
        let check = |what: &str, done: Result<(), String>, dir: &Path, date: Option<SystemTime>| {
            mode(dir, 0o755);
            assert_eq!(done.is_err(), locked_folder, "{case}, {what}: {done:?}");
            if let (false, Some(date)) = (locked_folder, date) {
                assert_eq!(modified(&dir.join(name)), date, "{case}, {what}");
            }
        };
        save(&host.join(name), b"same", 9_000);
        there(&inside);
        let done = switch_saves(&ad, &game, &host, &inside, true).map(drop);
        check("switch", done, &inside, Some(at(9_000)));

        let files = both(&host, &ad);
        for action in ["sync", "push_local", "pull_spark"] {
            let spark = ad.join(action);
            there(&spark);
            let restored = Restored::from([(host.join(name), at(50_000))]);
            let done = match action {
                "sync" => spark_sync::sync_title(&files, &[host.clone()], &spark, &restored, &Restored::new()).map(drop),
                _ => spark_sync::choose_version(&files, &[host.clone()], &spark, "1-1", action).map(drop),
            };
            check(action, done, &spark, (action == "sync").then(|| at(50_000)));
            if action != "sync" && !locked_folder {
                assert!(modified(&spark.join(name)) > at(1_000), "{action}");
            }
        }
    }
}
