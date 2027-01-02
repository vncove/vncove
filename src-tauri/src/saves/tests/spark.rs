//! Spark sync from one end to the other, against a folder that stands in for Spark's in iCloud Drive.
//! It runs what **Sync all** and **Compare & sync** run. `npm run check:spark` also runs the part
//! that needs Ren'Py.
use super::*;
use crate::saves::spark_sync::{compare_library_title, resolve_library_slot, sync_library_title, SparkSyncResult};
use std::collections::BTreeMap;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SLOT: &str = "1-1-LT1.save";
const TITLE: &str = "Moonlit Ferry";
/// Titles that a careless match would take for `TITLE`.
const ALIKE: [&str; 3] = ["Moonlit Ferry+", "Moonlit Ferry 2", "Moonlit_Ferry"];

type Contents = BTreeMap<PathBuf, (Vec<u8>, SystemTime)>;

/// A library with a title and others named like it, and Spark's folder with saves of the others.
struct Desk {
    temp: tempfile::TempDir,
    library: Vec<Game>,
    /// Spark's folder for all titles.
    spark: PathBuf,
    /// The folder that the reader chose in Settings, if any.
    chosen: Option<String>,
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_790_000_000 + seconds)
}

fn date(path: &Path, time: SystemTime) {
    fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
}

fn put(path: &Path, save: impl AsRef<[u8]>, seconds: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, save).unwrap();
    date(path, at(seconds));
}

/// Every file below a folder, with its date.
fn contents(dir: &Path) -> Contents {
    let files = walkdir::WalkDir::new(dir).into_iter().map(Result::unwrap).filter(|entry| entry.file_type().is_file());
    let read = |path: &Path| (fs::read(path).unwrap(), fs::metadata(path).unwrap().modified().unwrap());
    files.map(|entry| (entry.path().strip_prefix(dir).unwrap().to_path_buf(), read(entry.path()))).collect()
}

/// The copy that a sync kept of this save when it replaced it.
fn replaced(dir: &Path, side: &str, save: &[u8]) -> PathBuf {
    let start = format!("{SLOT}.conflict_{side}_");
    let mut files = fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path());
    let is_it = |path: &PathBuf| path.file_name().unwrap().to_str().unwrap().starts_with(&start) && fs::read(path).unwrap() == save;
    files.find(is_it).unwrap_or_else(|| panic!("the replaced save wasn’t kept in {}", dir.display()))
}

impl Desk {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        // A folder of this test's own, even here. See `sandbox::reader_folder`.
        let home = crate::sandbox::reader_folder(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert!(!home.join("Library/Mobile Documents/com~apple~CloudDocs").exists());
        let spark = home.join("Library/Mobile Documents/iCloud~com~ai~devl~Spark/Documents/Saves");
        fs::create_dir_all(&spark).unwrap();
        let mut library = Vec::new();
        for (index, title) in [TITLE].into_iter().chain(ALIKE).enumerate() {
            let game = Game { title: title.into(), ..sample_game(temp.path(), &format!("title-{index}")) };
            for (name, text) in [
                ("options.rpy", include_str!("../../../tests/fixtures/moonlit_ferry/game/options.rpy")),
                ("script.rpy", include_str!("../../../tests/fixtures/moonlit_ferry/game/script.rpy")),
            ] {
                put(&Path::new(&game.path).join("game").join(name), text, 0);
            }
            if index > 0 {
                put(&spark.join(title).join("saves").join(SLOT), title, 9_000);
            }
            library.push(game);
        }
        fs::create_dir_all(spark.join("MoonlitFerry/saves")).unwrap();
        // Only a Mac finds the folder by itself.
        let chosen = (!cfg!(target_os = "macos")).then(|| spark.to_str().unwrap().into());
        Self { temp, library, spark, chosen }
    }

    fn game(&self) -> &Game {
        &self.library[0]
    }

    /// The title's saves on this computer.
    fn local(&self) -> PathBuf {
        places(self.game(), self.temp.path()).dirs[0].clone()
    }

    /// The title's saves in Spark.
    fn remote(&self) -> PathBuf {
        self.spark.join("MoonlitFerry/saves")
    }

    fn try_sync(&self) -> Result<SparkSyncResult, String> {
        let alike = || ALIKE.map(|title| contents(&self.spark.join(title)));
        let before = alike();
        let done = sync_library_title(self.game(), &self.library, self.temp.path(), self.chosen.clone());
        assert!(alike() == before, "a sync changed the saves of a title with a similar name");
        let (result, folder) = done?;
        assert_eq!(folder, self.remote());
        Ok(result)
    }

    /// Sync, and check what was copied from Spark and to it.
    fn sync(&self, pulled: usize, pushed: usize) -> SparkSyncResult {
        let result = self.try_sync().unwrap();
        assert_eq!((result.pulled, result.pushed), (pulled, pushed), "from and to Spark: {}", result.message);
        result
    }

    /// What Compare & sync says about a slot. Closing it again is all that Cancel does.
    fn compare(&self, slot: &str) -> String {
        let before = (contents(self.temp.path()), contents(&self.spark));
        let found = compare_library_title(self.game(), &self.library, self.temp.path(), self.chosen.clone()).unwrap();
        // It may keep thumbnails and its own notes, but no save may change.
        let saves = |mut files: Contents| {
            files.retain(|path, _| path.to_string_lossy().contains(".save"));
            files
        };
        assert!(saves(before.0) == saves(contents(self.temp.path())) && before.1 == contents(&self.spark), "comparing changed a save");
        found.into_iter().find(|diff| diff.slot_key == slot).unwrap().status
    }

    fn try_choose(&self, slot: &str, action: &str) -> Result<String, String> {
        resolve_library_slot(self.game(), &self.library, self.temp.path(), self.chosen.clone(), slot, action)
    }

    fn choose(&self, slot: &str, action: &str) {
        self.try_choose(slot, action).unwrap();
    }

    /// Neither a sync nor a choice goes ahead, for this reason, and no save changes.
    fn refuses(&self, reason: &str) {
        let before = (contents(&self.local()), contents(&self.spark));
        for done in [self.try_sync().map(drop), self.try_choose("1-1", "pull_spark").map(drop), self.try_choose("1-1", "push_local").map(drop)] {
            let said = done.expect_err(reason);
            assert!(said.contains(reason), "{said}");
        }
        assert!((contents(&self.local()), contents(&self.spark)) == before, "a refused sync changed a save");
    }

    /// Go back to the oldest moment in the title's save history.
    fn restore_oldest(&self) {
        let run = |action, id| history::run(self.game(), self.temp.path(), action, id, None).unwrap();
        let list = serde_json::to_value(run("list", 0)).unwrap();
        let oldest = list["moments"].as_array().unwrap().last().expect("the history is empty")["id"].as_i64().unwrap();
        run("restore", oldest);
    }

    fn read(&self, dir: &Path) -> String {
        fs::read_to_string(dir.join(SLOT)).unwrap()
    }
}

#[test]
fn saves_go_both_ways_and_the_newer_one_wins_with_the_other_kept() {
    let desk = Desk::new();
    let (local, remote) = (desk.local(), desk.remote());
    for (index, name) in [SLOT, "quick-1-LT1.save", "auto-1-LT1.save"].into_iter().enumerate() {
        put(&local.join(name), format!("mac {name}"), index as u64);
    }
    put(&remote.join("2-1-LT1.save"), "phone 2-1", 10);
    desk.sync(1, 3);
    assert!(contents(&local) == contents(&remote));

    // Nothing is left to do, so nothing is touched.
    let before = (contents(&local), contents(&remote));
    assert_eq!(desk.sync(0, 0).unchanged, 4);
    assert!((contents(&local), contents(&remote)) == before);

    for (phone, mac, side, pulled) in [(100, 200, "spark", 0), (400, 300, "local", 1)] {
        put(&remote.join(SLOT), "phone", phone);
        put(&local.join(SLOT), "mac", mac);
        assert_eq!(desk.compare("1-1"), if pulled == 1 { "spark_newer" } else { "local_newer" });
        assert_eq!(desk.sync(pulled, 1 - pulled).conflicts, 1);
        let (winner, loser, folder) = if pulled == 1 { ("phone", "mac", &local) } else { ("mac", "phone", &remote) };
        assert_eq!([desk.read(&local), desk.read(&remote)], [winner, winner]);
        replaced(folder, side, loser.as_bytes());
        // The kept copy is no save of its own.
        desk.sync(0, 0);
    }
}

#[test]
fn an_older_save_wins_when_the_reader_chooses_it_and_stays() {
    for (action, winner) in [("pull_spark", "phone"), ("push_local", "mac")] {
        let desk = Desk::new();
        let (phone, mac) = if action == "pull_spark" { (100, 200) } else { (200, 100) };
        put(&desk.remote().join(SLOT), "phone", phone);
        put(&desk.local().join(SLOT), "mac", mac);
        desk.choose("1-1", action);
        desk.sync(0, 0);
        assert_eq!([desk.read(&desk.local()), desk.read(&desk.remote())], [winner, winner]);
    }
}

#[test]
fn different_saves_with_one_date_are_left_to_the_reader() {
    let desk = Desk::new();
    put(&desk.remote().join(SLOT), "phone", 100);
    put(&desk.local().join(SLOT), "mac", 100);
    assert_eq!(desk.sync(0, 0).unresolved, 1);
    assert_eq!(desk.compare("1-1"), "conflict");
    assert_eq!([desk.read(&desk.local()), desk.read(&desk.remote())], ["mac", "phone"]);
}

/// Their saves would mix, so neither may sync until the reader renames one.
#[test]
fn two_titles_with_one_folder_in_spark_are_refused() {
    let mut desk = Desk::new();
    put(&desk.local().join(SLOT), "mac", 100);
    put(&desk.remote().join(SLOT), "phone", 200);
    let twin = Game { title: TITLE.to_uppercase(), ..sample_game(desk.temp.path(), "twin") };
    desk.library.push(twin);
    let reason = "has the same sync folder";
    desk.refuses(reason);
    let compared = compare_library_title(desk.game(), &desk.library, desk.temp.path(), desk.chosen.clone());
    assert!(compared.unwrap_err().contains(reason));
}

#[test]
fn an_open_game_is_refused_until_it_is_closed() {
    let mut desk = Desk::new();
    // All tests share the list of open games.
    desk.library[0].id = uuid::Uuid::new_v4().to_string();
    put(&desk.local().join(SLOT), "mac", 100);
    put(&desk.remote().join(SLOT), "phone", 200);
    let open = || crate::PLAY_SESSIONS.lock().unwrap();
    open().get_or_insert_default().insert(desk.game().id.clone(), Instant::now());
    desk.refuses("Close the game first");
    open().get_or_insert_default().remove(&desk.game().id);
    desk.sync(1, 0);
    assert_eq!(desk.read(&desk.local()), "phone");
}

#[test]
fn what_a_sync_or_a_choice_replaced_can_be_restored_from_the_history() {
    let sync = |desk: &Desk| drop(desk.sync(1, 0));
    let choose = |desk: &Desk| desk.choose("1-1", "pull_spark");
    for replace in [&sync as &dyn Fn(&Desk), &choose] {
        let desk = Desk::new();
        put(&desk.local().join(SLOT), "mac", 100);
        put(&desk.remote().join(SLOT), "phone", 200);
        replace(&desk);
        assert_eq!(desk.read(&desk.local()), "phone");
        desk.restore_oldest();
        assert_eq!(desk.read(&desk.local()), "mac");
    }
}

/// A restored save has its own, older date, but it is what the reader chose last.
#[test]
fn a_restored_save_replaces_the_newer_one_in_spark() {
    let desk = Desk::new();
    put(&desk.local().join(SLOT), "first", 100);
    history::protect(desk.game(), desk.temp.path(), "After you played").unwrap();
    put(&desk.local().join(SLOT), "second", 200);
    put(&desk.local().join("2-1-LT1.save"), "made later", 200);
    desk.sync(0, 2);
    desk.restore_oldest();
    assert_eq!(desk.compare("1-1"), "local_newer");
    // The slot that the restore removed stays in Spark until the reader asks for it.
    assert_eq!(desk.sync(0, 1).held_back, 1);
    assert_eq!([desk.read(&desk.local()), desk.read(&desk.remote())], ["first", "first"]);
    assert!(!desk.local().join("2-1-LT1.save").exists());
}

/// A chosen save has its own, older date too. A save that another computer put in Spark before the
/// choice, and that arrives only now, must not win.
#[test]
fn a_chosen_save_wins_over_one_from_before_the_choice() {
    let desk = Desk::new();
    put(&desk.local().join(SLOT), "mac", 200);
    put(&desk.remote().join(SLOT), "phone", 100);
    desk.choose("1-1", "pull_spark");
    put(&desk.remote().join(SLOT), "arrives late", 300);
    desk.sync(0, 1);
    assert_eq!([desk.read(&desk.local()), desk.read(&desk.remote())], ["phone", "phone"]);
}

/// A game could make its save folder a link to somewhere else.
#[test]
#[cfg(unix)]
fn a_linked_save_folder_is_refused() {
    let desk = Desk::new();
    put(&desk.remote().join(SLOT), "phone", 200);
    let elsewhere = desk.temp.path().join("elsewhere");
    put(&elsewhere.join(SLOT), "private", 100);
    fs::create_dir_all(desk.local().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&elsewhere, desk.local()).unwrap();
    desk.refuses("it’s a link to another place");
    assert_eq!(desk.read(&elsewhere), "private");
}

/// With only its own title in the library, nothing says whose the other folders are.
#[test]
fn a_title_without_a_folder_in_spark_gets_one_of_its_own() {
    let mut desk = Desk::new();
    desk.library.truncate(1);
    fs::remove_dir_all(desk.spark.join("MoonlitFerry")).unwrap();
    let before = contents(&desk.spark);
    put(&desk.local().join(SLOT), "mac", 100);
    let (done, folder) = sync_library_title(desk.game(), &desk.library, desk.temp.path(), desk.chosen.clone()).unwrap();
    assert_eq!((done.pulled, done.pushed, folder.clone()), (0, 1, desk.spark.join(TITLE)));
    assert_eq!(desk.read(&folder), "mac");
    fs::remove_dir_all(folder).unwrap();
    assert!(contents(&desk.spark) == before);
}

/// Before macOS 14, a save that was only in iCloud had another name. Since then it has its own, and
/// reading it downloads it or fails.
#[test]
fn a_save_that_is_not_downloaded_yet_is_left_alone() {
    let desk = Desk::new();
    let stand_in = desk.remote().join(format!(".{SLOT}.icloud"));
    put(&stand_in, "not a save", 100);
    desk.sync(0, 0);
    assert_eq!(fs::read_to_string(&stand_in).unwrap(), "not a save");
    assert!(contents(&desk.local()).is_empty());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::remove_file(stand_in).unwrap();
        let save = desk.remote().join(SLOT);
        let allow = |mode| fs::set_permissions(&save, fs::Permissions::from_mode(mode)).unwrap();
        put(&save, "phone", 200);
        put(&desk.local().join(SLOT), "mac", 100);
        allow(0o000);
        if fs::read(&save).is_ok() {
            return; // Root can read it all the same.
        }
        desk.try_sync().unwrap_err();
        assert_eq!(desk.read(&desk.local()), "mac");
        allow(0o644);
        assert_eq!(desk.read(&desk.remote()), "phone");
        desk.sync(1, 0);
        assert_eq!(desk.read(&desk.local()), "phone");
    }
}

/// iCloud Drive should show a save only once all of it is there, but the reader may sync another way.
/// The whole save has to have a later date than the part, or it doesn't count as newer.
#[test]
fn a_save_that_has_half_arrived_gives_way_to_the_whole_one() {
    let desk = Desk::new();
    let (local, remote) = (desk.local(), desk.remote());
    put(&local.join(SLOT), "mac", 100);
    put(&remote.join(SLOT), "pho", 200);
    desk.sync(1, 0);
    replaced(&local, "local", b"mac");
    put(&remote.join(SLOT), "phone", 300);
    desk.sync(1, 0);
    assert_eq!(desk.read(&local), "phone");
}

#[test]
fn a_chosen_folder_is_used_and_never_swapped_for_icloud() {
    let mut desk = Desk::new();
    let around = desk.temp.path().join("Other cloud/Spark");
    fs::create_dir_all(around.parent().unwrap()).unwrap();
    fs::create_dir_all(&around).unwrap();
    fs::rename(&desk.spark, around.join("Saves")).unwrap();
    fs::create_dir_all(&desk.spark).unwrap();
    let icloud = std::mem::replace(&mut desk.spark, around.join("Saves"));
    put(&desk.local().join(SLOT), "mac", 100);
    // The folder with the titles, and the one around it.
    for chosen in [desk.spark.clone(), around.clone()] {
        desk.chosen = Some(chosen.to_str().unwrap().into());
        let _ = fs::remove_file(desk.remote().join(SLOT));
        desk.sync(0, 1);
        assert_eq!(desk.read(&desk.remote()), "mac");
    }
    fs::rename(&around, around.with_file_name("unplugged")).unwrap();
    let done = sync_library_title(desk.game(), &desk.library, desk.temp.path(), desk.chosen.clone());
    assert!(done.unwrap_err().contains("Sync folder unavailable"));
    assert!(contents(&icloud).is_empty());
}

/// Where a game was after it opened a save.
#[derive(Debug, PartialEq)]
struct Landing {
    slot: String,
    label: String,
    lamps: u32,
    /// The labels that the game has been through.
    trail: String,
    /// How often Ren'Py asked whether to trust the save.
    asked: u32,
}

/// One of the two devices, with a home and a copy of the game of its own.
struct Device {
    sdk: PathBuf,
    home: PathBuf,
    game: PathBuf,
    /// Where to save instead of in the home.
    saves: Option<PathBuf>,
}

impl Device {
    /// Open the game, do these things in it and close it.
    fn play(&self, scene: &str, lamps: u32, tasks: &str) -> Vec<Landing> {
        let out = self.home.join("landings.txt");
        let _ = fs::remove_file(&out);
        fs::create_dir_all(&self.home).unwrap();
        let log = self.home.join("log.txt");
        let log_file = fs::File::create(&log).unwrap();
        let mut command = Command::new(self.sdk.join("renpy.sh"));
        command.arg(&self.game).arg("run");
        if let Some(saves) = &self.saves {
            command.arg("--savedir").arg(saves);
        }
        let mut game = command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", &self.home)
            .envs([("SDL_VIDEODRIVER", "dummy"), ("SDL_AUDIODRIVER", "dummy")])
            .envs([("RENPY_RENDERER", "sw"), ("RENPY_PERFORMANCE_TEST", "0")])
            .envs([("FERRY_DO", tasks), ("FERRY_SCENE", scene)])
            .env("FERRY_LAMPS", lamps.to_string())
            .env("FERRY_OUT", &out)
            .stdin(Stdio::null())
            .stdout(log_file.try_clone().unwrap())
            .stderr(log_file)
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = game.try_wait().unwrap() {
                break Some(status);
            }
            if start.elapsed() > Duration::from_secs(60) {
                game.kill().unwrap();
                game.wait().unwrap();
                break None;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        let said = fs::read_to_string(&log).unwrap_or_default();
        assert!(status.is_some_and(|status| status.success()), "Ren’Py ended with {status:?}: {said}");
        let landings = fs::read_to_string(out).unwrap_or_default();
        let landings: Vec<_> = landings.lines().map(|line| line.split('\t').collect::<Vec<_>>()).collect();
        assert_eq!(landings.len(), tasks.matches("load:").count(), "{said}");
        let read = |line: Vec<&str>| Landing {
            slot: line[0].into(),
            label: line[1].into(),
            lamps: line[2].parse().unwrap(),
            trail: line[3].into(),
            asked: line[4].parse().unwrap(),
        };
        landings.into_iter().map(read).collect()
    }

    /// Open a save in a fresh start of the game, and check where that leads.
    fn opens(&self, slot: &str, label: &str, lamps: u32) -> u32 {
        let [found] = self.play("pier", 0, &format!("load:{slot}")).try_into().unwrap();
        let expected = Landing { slot: slot.into(), label: label.into(), lamps, trail: label.into(), asked: found.asked };
        assert_eq!(found, expected);
        found.asked
    }
}

#[test]
#[ignore = "needs a Ren’Py SDK: use `npm run check:spark`"]
fn renpy_opens_what_was_synced_on_both_devices() {
    let sdk = PathBuf::from(std::env::var_os("VNCOVE_RENPY_SDK").expect("VNCOVE_RENPY_SDK is the SDK’s folder"));
    let desk = Desk::new();
    let (local, remote) = (desk.local(), desk.remote());
    let sandbox = crate::sandbox::sandbox_root(desk.temp.path(), &desk.game().id);
    let mac = Device { sdk: sdk.clone(), home: crate::sandbox::sandbox_home(&sandbox), game: desk.game().path.clone().into(), saves: None };
    let phone = Device { sdk, home: desk.temp.path().join("phone"), game: desk.temp.path().join("phone-game"), saves: Some(remote.clone()) };
    // Both have the same download. A save names lines of the compiled script, so compile it only once.
    mac.play("pier", 0, "");
    for name in ["options", "script"].into_iter().flat_map(|name| [format!("{name}.rpy"), format!("{name}.rpyc")]) {
        put(&phone.game.join("game").join(&name), fs::read(mac.game.join("game").join(&name)).unwrap(), 0);
    }
    // On a phone, Ren'Py doesn't save beside the game too. It can't make a folder where a file is.
    put(&phone.game.join("game/saves"), "", 0);
    let bytes = |dir: &Path, slot: &str| fs::read(dir.join(format!("{slot}-LT1.save"))).unwrap();
    let same = |slot: &str| assert!(bytes(&local, slot) == bytes(&remote, slot), "slot {slot} differs");
    let passed = |what: &str| println!("  ok  {what}");

    mac.play("pier", 1, "save:1-1 quick auto");
    desk.sync(0, 3);
    for slot in ["1-1", "quick-1", "auto-1"] {
        same(slot);
    }
    // It asks whether to open a save from another device, and then whether to trust that device.
    let asks = phone.opens("1-1", "pier", 1);
    assert!([0, 2].contains(&asks));
    assert_eq!(phone.opens("quick-1", "pier", 1) + phone.opens("auto-1", "pier", 1), 0);
    passed("Mac to phone: a save, a quick save and an autosave");

    phone.play("lighthouse", 2, "save:1-1 save:2-1 quick");
    // Ren'Py moved the quick save from before to `quick-2`.
    desk.sync(4, 0);
    for slot in ["1-1", "2-1", "quick-1", "quick-2"] {
        same(slot);
    }
    assert_eq!(mac.opens("1-1", "lighthouse", 2), asks);
    mac.opens("2-1", "lighthouse", 2);
    mac.opens("quick-1", "lighthouse", 2);
    mac.opens("quick-2", "pier", 1);
    mac.opens("auto-1", "pier", 1);
    passed("phone to Mac, and the autosave that didn’t change still opens");

    let before = (contents(&local), contents(&remote));
    desk.sync(0, 0);
    assert!(before == (contents(&local), contents(&remote)));
    passed("saves that didn’t change aren’t touched");

    phone.play("island", 3, "save:1-1");
    mac.play("pier", 4, "save:1-1");
    let phones = bytes(&remote, "1-1");
    assert_eq!(desk.compare("1-1"), "local_newer");
    phone.opens("1-1", "island", 3);
    mac.opens("1-1", "pier", 4);
    passed("changed on both: comparing and cancelling leaves both");
    desk.sync(0, 1);
    phone.opens("1-1", "pier", 4);
    let kept = replaced(&remote, "spark", &phones);
    passed("changed on both: the Mac’s newer save wins");
    fs::remove_file(remote.join(SLOT)).unwrap();
    fs::rename(&kept, remote.join(SLOT)).unwrap();
    date(&remote.join(SLOT), SystemTime::now());
    phone.opens("1-1", "island", 3);
    desk.sync(1, 0);
    mac.opens("1-1", "island", 3);
    passed("the phone’s save comes back from its conflict copy");

    mac.play("lighthouse", 5, "save:1-1");
    phone.play("pier", 6, "save:1-1");
    let macs = bytes(&local, "1-1");
    desk.sync(1, 0);
    mac.opens("1-1", "pier", 6);
    let kept = replaced(&local, "local", &macs);
    passed("changed on both: the phone’s newer save wins");
    fs::remove_file(local.join(SLOT)).unwrap();
    fs::rename(&kept, local.join(SLOT)).unwrap();
    date(&local.join(SLOT), SystemTime::now());
    mac.opens("1-1", "lighthouse", 5);
    desk.sync(0, 1);
    phone.opens("1-1", "lighthouse", 5);
    passed("the Mac’s save comes back from its conflict copy");

    phone.play("island", 7, "save:1-1");
    let older = bytes(&remote, "1-1");
    mac.play("pier", 8, "save:1-1");
    desk.choose("1-1", "pull_spark");
    assert!(bytes(&local, "1-1") == older && bytes(&remote, "1-1") == older);
    mac.opens("1-1", "island", 7);
    desk.sync(0, 0);
    mac.opens("1-1", "island", 7);
    passed("an older save from the phone, chosen by hand, stays");

    mac.play("pier", 9, "save:1-1");
    phone.play("lighthouse", 10, "save:1-1");
    let now = SystemTime::now();
    for dir in places(desk.game(), desk.temp.path()).dirs.iter().flat_map(|dir| [dir.clone(), dir.join("sync")]).chain([remote.clone()]) {
        if dir.join(SLOT).is_file() {
            date(&dir.join(SLOT), now);
        }
    }
    assert_eq!(desk.sync(0, 0).unresolved, 1);
    mac.opens("1-1", "pier", 9);
    phone.opens("1-1", "lighthouse", 10);
    passed("different saves with one date: both stay");
}
