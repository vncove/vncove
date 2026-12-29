//! Everything decided about a launch before anything runs: folders, environment, runtime and,
//! above all, whether and how the title is sandboxed. `launch_game` and the containment tests
//! both start titles from here.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::containment::{Containment, Policy};
use crate::cores::host::SpawnedProcess;
use crate::cores::{self, EngineCore};
use crate::db::Game;
use crate::engine::{self, Engine, LaunchOptions};
use crate::game_files::{chosen, title_folder, GameFiles};
use crate::{containment, private_copy, renpy_sdk, sandbox, saves};

/// Why Continue stops for a save that the engine would ask about. The reader can still load it
/// from inside the game.
pub const SAVE_NOT_TRUSTED: &str = "SAVE_NOT_TRUSTED";

pub struct LaunchPlan {
    game_path: PathBuf,
    engine: Engine,
    env: Option<HashMap<String, String>>,
    containment: Containment,
    opts: LaunchOptions,
}

impl LaunchPlan {
    /// Prepare `game`, creating its sandbox folders and private copy and seeding its saves when it
    /// has them.
    pub fn new(game: &Game, app_data: &Path, load_slot: Option<String>) -> Result<Self, String> {
        if game.sandboxed && needs_wine(game, app_data) {
            // Whether the folder holds the library was checked before.
            return Err(why_not_wine(game, app_data, None));
        }
        let engine: Engine = game.engine.parse().unwrap_or(Engine::Other);
        let core = cores::get(engine.clone());
        let mut game_path = PathBuf::from(&game.path);
        let caps = core.capabilities();
        let (mut env, mut wine_prefix, mut containment) = (None, None, Containment::Off);
        if game.sandboxed {
            let root = sandbox::ensure_sandbox_dirs(app_data, &game.id)?;
            core.prepare_sandbox(&root)?;
            seed_saves(game, app_data)?;
            env = Some(sandbox::launch_env(&root).into_iter().collect());
            wine_prefix = Some(sandbox::wine_prefix(&root));
            let copy = private_copy::prepare(game, app_data)?;
            let writable = match &copy {
                Some(copy) => vec![title_folder(copy)],
                None => save_folders(core, &game_path),
            };
            game_path = copy.unwrap_or(game_path);
            containment = Containment::On(Policy {
                writable,
                game: title_folder(&game_path),
                allow_network: !game.block_network,
                root,
            });
        }
        if let Some(slot) = load_slot.as_deref().filter(|_| !needs_wine(game, app_data)) {
            if core.asks_before_loading(&cores::SaveCtx::of(game, app_data), slot) {
                return Err(SAVE_NOT_TRUSTED.into());
            }
        }
        let opts = LaunchOptions {
            pinned_runtime: pinned_runtime(game),
            a11y_tts: game.a11y_tts && caps.a11y_tts,
            a11y_fonts: game.a11y_fonts,
            a11y_translate: game.a11y_translate,
            override_annoyances: game.override_annoyances && caps.override_annoyances,
            wine_prefix,
            load_slot: load_slot.filter(|_| caps.load_slot_supported || caps.continue_supported),
            auto_matched_sdk: matched_runtime(game, app_data),
            tweaks: game.tweaks.clone(),
        };
        Ok(Self { game_path, engine, env, containment, opts })
    }

    pub fn start(self) -> Result<SpawnedProcess, String> {
        engine::launch_game_with_opts(&self.game_path, &self.engine, self.env.as_ref(), &self.containment, self.opts)
    }
}

/// The engine's save folders inside the game. They have to exist before the rest of the game
/// becomes read-only.
fn save_folders(core: &dyn EngineCore, game_path: &Path) -> Vec<PathBuf> {
    let files = GameFiles::title(game_path);
    let mut dirs = core.writable_dirs(&title_folder(game_path));
    dirs.retain(|dir| {
        files.is_dir(dir) || dir.parent().is_some_and(|parent| files.is_dir(parent)) && files.create_dir_all(dir).is_ok()
    });
    dirs
}

/// Bring saves kept in the game's folder, such as ones imported from iCloud, into the sandbox.
fn seed_saves(game: &Game, app_data: &Path) -> Result<(), String> {
    if game.engine != "renpy" {
        return Ok(());
    }
    let places = saves::places(game, app_data);
    let Some((dir, others)) = places.dirs.split_first() else { return Ok(()) };
    // Only what the reader could replace by a real folder is worth stopping for.
    for other in others.iter().filter(|other| places.files.is_dir(other)) {
        places.files.check_save_folder(dir)?;
        saves::seed_renpy_slots(&places.files, other, dir)?;
    }
    Ok(())
}

fn pinned_runtime(game: &Game) -> Option<PathBuf> {
    game.pinned_runtime.as_ref().map(PathBuf::from).filter(|p| chosen::exists(p))
}

/// A registered Ren'Py runtime that suits this title, when none is pinned. Tried before Wine.
fn matched_runtime(game: &Game, app_data: &Path) -> Option<PathBuf> {
    if pinned_runtime(game).is_some() {
        return None;
    }
    suited_runtime(game, app_data).path
}

/// The version of the engine a title was made with, and the registered runtime that suits it.
#[derive(Debug, Default, PartialEq, serde::Serialize)]
pub struct SuitedRuntime {
    pub version: Option<String>,
    pub path: Option<PathBuf>,
    /// VNCove can download one that does.
    pub in_catalog: bool,
    /// The one to download, if none is registered: also not older than what the title was last played on.
    pub download: Option<renpy_sdk::SdkDownload>,
    /// What the title was last played on, if that is why no registered runtime suits it: all of its
    /// series are older.
    pub newer_than_registered: Option<String>,
}

/// The runtime to run this title on, whatever it is pinned to.
/// The registry is Ren'Py-only until a multi-engine host-runtime service exists.
pub fn suited_runtime(game: &Game, app_data: &Path) -> SuitedRuntime {
    let core = cores::get_by_str(&game.engine);
    if !core.capabilities().host_runtime_match {
        return SuitedRuntime::default();
    }
    let version = cores::renpy::discover_sdk_version(Path::new(&game.path)).map(|v| cores::renpy::without_build(&v));
    let registered: Vec<cores::RuntimeInfo> = renpy_sdk::list_sdks(app_data)
        .into_iter()
        .map(|sdk| cores::RuntimeInfo { id: sdk.id, label: sdk.label, path: PathBuf::from(sdk.path), version: sdk.version })
        .collect();
    let catalog: Vec<cores::RuntimeInfo> = renpy_sdk::catalog_versions()
        .map(|v| cores::RuntimeInfo { id: v.into(), label: v.into(), path: v.into(), version: Some(v.into()) })
        .collect();
    let path = core.match_host_runtime(version.as_deref(), game.last_sdk.as_deref(), &registered);
    let in_catalog = core.match_host_runtime(version.as_deref(), None, &catalog).is_some();
    let only_older = path.is_none() && core.match_host_runtime(version.as_deref(), None, &registered).is_some();
    let newer_than_registered = game.last_sdk.clone().filter(|_| only_older);
    let download = core.match_host_runtime(version.as_deref(), game.last_sdk.as_deref(), &catalog)
        .filter(|_| path.is_none())
        .and_then(|found| renpy_sdk::sdk_download(found.to_str()?));
    SuitedRuntime { version, path, in_catalog, download, newer_than_registered }
}

/// Why a Windows game that [`needs_wine`] isn't opened, and what to do. An SDK runs it without
/// Wine, inside the sandbox, so that comes first, after moving a title that no sandbox could hold
/// where it is. `library` is where the reader keeps titles.
pub fn why_not_wine(game: &Game, app_data: &Path, library: Option<&Path>) -> String {
    let wine = cores::host::WINE_NOT_CONTAINED;
    if !cores::get_by_str(&game.engine).capabilities().host_runtime_match {
        return wine.into();
    }
    let SuitedRuntime { version, in_catalog, newer_than_registered, .. } = suited_runtime(game, app_data);
    if version.is_none() || in_catalog {
        if let Err(why) = containment::check_folder(&title_folder(Path::new(&game.path)), app_data, library) {
            return why;
        }
    }
    if let Some(last) = newer_than_registered {
        return format!("You last played this Windows game with Ren’Py {last}, and an older version may not load its saves. Add that version or a newer one of the same series in Settings, or pin another SDK for this title. Sandbox can stay on.");
    }
    let Some(version) = version else {
        let wine = wine.replacen("This Windows game", "it", 1);
        return format!("This Windows game may open with a Ren’Py SDK, and Sandbox can stay on. VNCove can’t tell which version it needs, so try one for Ren’Py 8, then one for Ren’Py 7. If neither works, {wine}");
    };
    let made_with = format!("This Windows game was made with Ren’Py {version}");
    if in_catalog {
        let series = version.split('.').next().unwrap_or_default();
        format!("{made_with}. To open it on this Mac, download an SDK for Ren’Py {series} in Settings. Sandbox can stay on.")
    } else {
        format!("{made_with}, and VNCove has no SDK for that version. {}", wine.replacen("This Windows game", "It", 1))
    }
}

/// Whether opening this title here would take Wine, which VNCove can't contain.
pub fn needs_wine(game: &Game, app_data: &Path) -> bool {
    let path = Path::new(&game.path);
    let files = GameFiles::title(path);
    cfg!(target_os = "macos")
        && cores::host::find_app_bundles(path).is_empty()
        && !["renpy.sh", "start.sh", "launch.sh", "run.sh"].iter().any(|sh| files.is_file(&path.join(sh)))
        && cores::host::find_windows_exe(path).is_some()
        && pinned_runtime(game).is_none()
        && matched_runtime(game, app_data).is_none()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    fn title(path: &Path) -> Game {
        serde_json::from_value(serde_json::json!({
            "id": "g", "title": "Title", "path": path, "engine": "renpy", "sandboxed": true,
            "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
        }))
        .unwrap()
    }

    /// Ren'Py asks before it loads a save that was signed elsewhere, and a game that is still
    /// starting may fail at that.
    #[test]
    fn a_save_from_elsewhere_is_left_to_the_games_own_load_screen() {
        let temp = tempfile::tempdir().unwrap();
        let (ad, path) = (temp.path().join("data"), temp.path().join("Title"));
        let save = path.join("game/saves/1-1-LT1.save");
        fs::create_dir_all(save.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(&save).unwrap());
        zip.start_file("signatures", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut zip, b"signature RVZJTA== c2ln\n").unwrap();
        zip.finish().unwrap();
        let game = title(&path);
        let open = |slot: Option<&str>| LaunchPlan::new(&game, &ad, slot.map(Into::into)).map(drop);
        assert_eq!(open(Some("1-1")), Err(SAVE_NOT_TRUSTED.into()));
        assert_eq!(open(None), Ok(()));

        // The reader said yes in the game.
        let saves = saves::get_save_dir_for_game(&path, &Engine::RenPy, true, Some(&ad), "g");
        let tokens = saves.with_file_name("tokens");
        fs::create_dir_all(&tokens).unwrap();
        fs::write(tokens.join("security_keys.txt"), "verifying-key RVZJTA==\n").unwrap();
        assert_eq!(open(Some("1-1")), Ok(()));
    }

    /// Continue offers the saves inside a Mac app, so the sandboxed game has to find them.
    #[test]
    fn saves_inside_a_mac_app_reach_the_sandbox() {
        let temp = tempfile::tempdir().unwrap();
        let (ad, app) = (temp.path().join("data"), temp.path().join("Title.app"));
        let saves = app.join("Contents/Resources/autorun/game/saves");
        fs::create_dir_all(&saves).unwrap();
        fs::write(saves.join("1-1-LT1.save"), "progress").unwrap();
        let game = title(&app);
        LaunchPlan::new(&game, &ad, Some("1-1".into())).unwrap();
        let inside = saves::get_save_dir_for_game(&app, &Engine::RenPy, true, Some(&ad), "g");
        assert_eq!(fs::read_to_string(inside.join("1-1-LT1.save")).unwrap(), "progress");
    }

    /// A Windows build runs on the runtime of its own series, and one it is pinned to can't hide that.
    #[test]
    fn a_title_is_matched_to_a_runtime_of_its_own_series() {
        let temp = tempfile::tempdir().unwrap();
        let (ad, path) = (temp.path().join("data"), temp.path().join("Title"));
        for file in ["game/script.rpyc", "Title.exe"] {
            fs::create_dir_all(path.join(file).parent().unwrap()).unwrap();
            fs::write(path.join(file), "x").unwrap();
        }
        fs::write(path.join("game/script_version.txt"), "(7, 3, 5)").unwrap();
        let sdk = |version: &str| renpy_sdk::sdks_root(&ad).join(version);
        let install = |version: &str| {
            fs::create_dir_all(sdk(version)).unwrap();
            fs::write(sdk(version).join("renpy.sh"), "").unwrap();
        };
        install("8.5.3");
        let mut game = title(&path);
        let suited = |game: &Game| suited_runtime(game, &ad);
        let download = renpy_sdk::sdk_download("7.8.3");
        assert!(download.is_some());
        assert_eq!(suited(&game), SuitedRuntime { version: Some("7.3.5".into()), in_catalog: true, download, ..Default::default() });
        // One that can't load the saves since isn't offered.
        let ahead = Game { last_sdk: Some("7.9.0".into()), ..game.clone() };
        assert_eq!(suited(&ahead).download, None);
        assert_eq!(needs_wine(&game, &ad), cfg!(target_os = "macos"));

        install("7.8.3");
        let own = SuitedRuntime { version: Some("7.3.5".into()), path: Some(sdk("7.8.3")), in_catalog: true, download: None, newer_than_registered: None };
        assert_eq!(suited(&game), own);
        assert!(!needs_wine(&game, &ad));
        assert_eq!(LaunchPlan::new(&game, &ad, None).unwrap().opts.auto_matched_sdk, Some(sdk("7.8.3")));

        game.pinned_runtime = Some(sdk("8.5.3").to_string_lossy().into_owned());
        assert_eq!(suited(&game), own);
        let opts = LaunchPlan::new(&game, &ad, None).unwrap().opts;
        assert_eq!((opts.pinned_runtime, opts.auto_matched_sdk), (Some(sdk("8.5.3")), None));
    }

    /// Its saves come from the newer SDK, and Ren'Py can't load those in an older one.
    #[test]
    fn adding_an_older_sdk_does_not_move_a_title_to_it() {
        let temp = tempfile::tempdir().unwrap();
        let (ad, path) = (temp.path().join("data"), temp.path().join("Title"));
        for file in ["game/script.rpyc", "Title.exe"] {
            fs::create_dir_all(path.join(file).parent().unwrap()).unwrap();
            fs::write(path.join(file), "x").unwrap();
        }
        fs::write(path.join("game/script_version.txt"), "(7, 4, 2)").unwrap();
        let sdk = |version: &str| renpy_sdk::sdks_root(&ad).join(version);
        let install = |version: &str| {
            fs::create_dir_all(sdk(version)).unwrap();
            fs::write(sdk(version).join("renpy.sh"), "").unwrap();
        };
        let mut game = title(&path);
        install("7.8.3");
        assert_eq!(suited_runtime(&game, &ad).path, Some(sdk("7.8.3")));
        game.last_sdk = Some("7.8.3".into());
        install("7.4.2");
        assert_eq!(LaunchPlan::new(&game, &ad, None).unwrap().opts.auto_matched_sdk, Some(sdk("7.8.3")));

        // The reader's pin still counts.
        game.pinned_runtime = Some(sdk("7.4.2").to_string_lossy().into_owned());
        assert_eq!(LaunchPlan::new(&game, &ad, None).unwrap().opts.pinned_runtime, Some(sdk("7.4.2")));
        game.pinned_runtime = None;

        // Without the newer one, the reader decides.
        fs::remove_dir_all(sdk("7.8.3")).unwrap();
        assert_eq!(suited_runtime(&game, &ad).path, None);
        if cfg!(target_os = "macos") {
            let why = LaunchPlan::new(&game, &ad, None).map(drop).unwrap_err();
            assert!(why.starts_with("You last played this Windows game with Ren’Py 7.8.3, and an older version may not load its saves."), "{why}");
        }
    }

    /// Turning the sandbox off for a game that an SDK can run would be for nothing.
    #[test]
    fn a_windows_game_that_an_sdk_can_run_is_never_sent_to_wine() {
        let temp = tempfile::tempdir().unwrap();
        let (ad, path) = (temp.path().join("data"), temp.path().join("Title"));
        fs::create_dir_all(path.join("game")).unwrap();
        fs::write(path.join("game/script.rpyc"), "x").unwrap();
        fs::write(path.join("Title.exe"), "x").unwrap();
        let game = title(&path);
        let made_with = |version: &str| {
            fs::write(path.join("game/script_version.txt"), version).unwrap();
            let suited = suited_runtime(&game, &ad);
            (why_not_wine(&game, &ad, None), suited.version.unwrap_or_default(), suited.in_catalog)
        };
        for (script, version, series) in [("(7, 3, 5)", "7.3.5", "7"), ("(8, 0, 1)", "8.0.1", "8")] {
            let why = format!("This Windows game was made with Ren’Py {version}. To open it on this Mac, download an SDK for Ren’Py {series} in Settings. Sandbox can stay on.");
            assert_eq!(made_with(script), (why.clone(), version.into(), true));
            if cfg!(target_os = "macos") {
                assert_eq!(LaunchPlan::new(&game, &ad, None).map(drop), Err(why));
            }
        }
        let why = format!("This Windows game was made with Ren’Py 6.99.14, and VNCove has no SDK for that version. {}", cores::host::WINE_NOT_CONTAINED.replacen("This Windows game", "It", 1));
        assert_eq!(made_with("(6, 99, 14)"), (why, "6.99.14".into(), false));
        // An SDK is worth a try before Wine, also without knowing which.
        let why = "This Windows game may open with a Ren’Py SDK, and Sandbox can stay on. VNCove can’t tell which version it needs, so try one for Ren’Py 8, then one for Ren’Py 7. If neither works, it needs Wine, and VNCove can’t sandbox Wine. It would run with full access to your files. Turn Sandbox off for this title only if you trust where it came from.";
        assert_eq!(made_with("unknown"), (why.into(), String::new(), false));
        if cfg!(target_os = "macos") {
            assert_eq!(LaunchPlan::new(&game, &ad, None).map(drop), Err(why.into()));
        }
        // Another engine's game has no use for one.
        let other = Game { engine: "other".into(), ..game.clone() };
        assert_eq!(why_not_wine(&other, &ad, None), cores::host::WINE_NOT_CONTAINED);
    }

    /// With an SDK the sandbox could stay on, but not where a title's files lie among other things.
    #[test]
    fn a_windows_game_without_a_folder_of_its_own_is_told_to_move_first() {
        let temp = tempfile::tempdir().unwrap();
        // VNCove's own data is one of the folders that hold other things.
        let ad = temp.path().join("data");
        let path = ad.join("Title");
        fs::create_dir_all(path.join("game")).unwrap();
        fs::write(path.join("game/script.rpyc"), "x").unwrap();
        fs::write(path.join("Title.exe"), "x").unwrap();
        fs::write(path.join("game/script_version.txt"), "(7, 3, 5)").unwrap();
        let game = title(&path);
        let why = why_not_wine(&game, &ad, None);
        assert!(why.contains("Move the game into a folder of its own") && !why.contains("can stay on"), "{why}");
        fs::write(path.join("game/script_version.txt"), "unknown").unwrap();
        assert_eq!(why_not_wine(&game, &ad, None), why);
        fs::write(path.join("game/script_version.txt"), "(7, 3, 5)").unwrap();
        if cfg!(target_os = "macos") {
            assert_eq!(LaunchPlan::new(&game, &ad, None).map(drop), Err(why));
        }
        // No folder would help this one.
        fs::write(path.join("game/script_version.txt"), "(6, 99, 14)").unwrap();
        assert!(why_not_wine(&game, &ad, None).contains("needs Wine"));
    }

    /// The game may change its copy, and never the installed files.
    #[test]
    fn a_title_that_changes_its_own_files_runs_from_its_copy() {
        for app in [false, true] {
            let temp = tempfile::tempdir().unwrap();
            let ad = temp.path().join("data");
            let path = temp.path().join(if app { "Title.app" } else { "Title" });
            let root = if app { path.join("Contents/Resources/autorun") } else { path.clone() };
            for file in ["game/script.rpyc", "characters/ann.chr"] {
                fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
                fs::write(root.join(file), "x").unwrap();
            }
            let mut game = title(&path);
            let plan = LaunchPlan::new(&game, &ad, None).unwrap();
            let Containment::On(policy) = &plan.containment else { panic!("not contained") };
            let copy = crate::private_copy::folder(&ad, "g").unwrap();
            assert_eq!((&policy.game, &policy.writable, &plan.game_path), (&copy, &vec![copy.clone()], &copy));
            assert_ne!(copy, path);
            game.sandboxed = false;
            assert_eq!(LaunchPlan::new(&game, &ad, None).unwrap().game_path, path);
        }
    }

    /// A title that ships its save folder as a link must not get another title's saves copied to it.
    #[test]
    fn saves_are_not_seeded_through_a_link() {
        use std::os::unix::fs::symlink;
        for linked in ["game/saves", "game"] {
            let temp = tempfile::tempdir().unwrap();
            let (ad, title, other) = (temp.path().join("data"), temp.path().join("Title"), temp.path().join("Other"));
            fs::create_dir_all(other.join("saves")).unwrap();
            for place in [&other, &other.join("saves")] {
                fs::write(place.join("1-1-LT1.save"), "another title's").unwrap();
            }
            fs::create_dir_all(title.join(linked).parent().unwrap()).unwrap();
            symlink(&other, title.join(linked)).unwrap();
            let game = self::title(&title);

            LaunchPlan::new(&game, &ad, None).expect("a link of the reader's own doesn't stop the title");
            let copied = walkdir::WalkDir::new(&ad).into_iter().flatten().find(|e| e.file_name() == "1-1-LT1.save");
            assert!(copied.is_none(), "{linked}: {copied:?}");
        }
    }
}
