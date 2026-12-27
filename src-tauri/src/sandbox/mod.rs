use std::path::{Path, PathBuf};

use crate::game_files::GameFiles;

/// Bundle identifier from `tauri.conf.json`; Tauri names the app data folder after it.
pub const APP_IDENTIFIER: &str = "com.vncove.desktop";

/// One of the reader's own folders, by the environment variable that names it, such as `HOME`.
/// Whatever looks for saves outside a sandbox starts from here.
#[cfg(not(test))]
pub fn reader_folder(variable: &str) -> Option<PathBuf> {
    std::env::var_os(variable).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// A test makes, changes and deletes saves, so each has a home of its own instead.
#[cfg(test)]
pub fn reader_folder(variable: &str) -> Option<PathBuf> {
    let home = || tests::HOME.with_borrow(|home| home.path().canonicalize().unwrap());
    match variable {
        "HOME" if cfg!(unix) => Some(home()),
        "USERPROFILE" if cfg!(windows) => Some(home()),
        "APPDATA" if cfg!(windows) => Some(home().join("appdata")),
        _ => None,
    }
}

/// The app data folder Tauri's `app_data_dir` resolves to, for code that runs without an
/// `AppHandle`: `~/Library/Application Support/<id>` on macOS, `%APPDATA%\<id>` on Windows
/// and `$XDG_DATA_HOME/<id>` (default `~/.local/share/<id>`) elsewhere.
pub fn default_app_data_dir() -> Option<PathBuf> {
    let base = if cfg!(target_os = "macos") {
        reader_folder("HOME")?.join("Library").join("Application Support")
    } else if cfg!(target_os = "windows") {
        reader_folder("APPDATA")?
    } else {
        reader_folder("XDG_DATA_HOME").or_else(|| reader_folder("HOME").map(|h| h.join(".local").join("share")))?
    };
    Some(base.join(APP_IDENTIFIER))
}

/// Root directory for one game’s isolated writable state.
pub fn sandbox_root(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("sandboxes").join(game_id)
}

pub fn sandbox_home(root: &Path) -> PathBuf {
    root.join("home")
}

pub fn sandbox_tmp(root: &Path) -> PathBuf {
    root.join("tmp")
}

/// Create home / tmp / XDG dirs under the sandbox root.
pub fn ensure_sandbox_dirs(app_data: &Path, game_id: &str) -> Result<PathBuf, String> {
    let root = sandbox_root(app_data, game_id);
    let dirs = [
        root.clone(),
        sandbox_home(&root),
        sandbox_tmp(&root),
        root.join("xdg-config"),
        root.join("xdg-data"),
        root.join("xdg-cache"),
    ];
    let files = GameFiles::sandbox(app_data, game_id);
    for dir in &dirs {
        files.create_dir_all(dir)
            .map_err(|e| format!("Failed to create sandbox dir {}: {e}", dir.display()))?;
    }
    // macOS Ren'Py uses ~/Library/RenPy under HOME — prepared by RenPy core on launch,
    // not here for every engine.
    let _ = game_id;
    Ok(root)
}

/// Environment variables that redirect writes into the sandbox.
pub fn launch_env(sandbox_root: &Path) -> Vec<(String, String)> {
    let home = sandbox_home(sandbox_root);
    let tmp = sandbox_tmp(sandbox_root);
    let config = sandbox_root.join("xdg-config");
    let data = sandbox_root.join("xdg-data");
    let cache = sandbox_root.join("xdg-cache");
    vec![
        ("HOME".into(), home.to_string_lossy().into_owned()),
        ("TMPDIR".into(), tmp.to_string_lossy().into_owned()),
        ("TEMP".into(), tmp.to_string_lossy().into_owned()),
        ("TMP".into(), tmp.to_string_lossy().into_owned()),
        ("XDG_CONFIG_HOME".into(), config.to_string_lossy().into_owned()),
        ("XDG_DATA_HOME".into(), data.to_string_lossy().into_owned()),
        ("XDG_CACHE_HOME".into(), cache.to_string_lossy().into_owned()),
        // User folder is the sandboxed home for engines that key off USERPROFILE
        ("USERPROFILE".into(), home.to_string_lossy().into_owned()),
        ("LOCALAPPDATA".into(), data.to_string_lossy().into_owned()),
        ("APPDATA".into(), config.to_string_lossy().into_owned()),
    ]
}

/// Whether a name that a game chose stays a single folder when it is added to a path.
pub fn is_plain_name(name: &str) -> bool {
    !name.contains(['/', '\\', ':', '\0'])
        && matches!(Path::new(name).components().next(), Some(std::path::Component::Normal(_)))
}

/// Turn the sandbox on, and the network off, for titles from before that was the default. Runs
/// once, so a title the reader turns it off for later stays off. Later starts only try again to
/// bring the saves that couldn't be brought along.
pub fn contain_existing_titles(conn: &rusqlite::Connection, app_data: &Path) -> Result<(), String> {
    const DONE: &str = "sandbox_is_default";
    let err = |e: rusqlite::Error| e.to_string();
    let done = crate::db::get_setting(conn, DONE).map_err(err)?.is_some();
    for mut game in crate::db::get_all_games(conn).map_err(err)? {
        if done && (!game.sandboxed || saves_left_behind(conn, &game.id)?.is_none()) {
            continue;
        }
        if done || !game.sandboxed {
            // A title whose saves can't be brought along is sandboxed all the same. The reader
            // hears of it when they open it.
            note_left_behind(conn, &game.id, bring_saves(app_data, &game).err().as_deref())?;
        }
        if !done {
            (game.sandboxed, game.block_network) = (true, true);
            crate::db::update_game(conn, &game).map_err(err)?;
        }
    }
    crate::db::set_setting(conn, DONE, "1").map_err(err)
}

/// Copy a title's saves into its sandbox. The originals stay where they are.
pub fn bring_saves(app_data: &Path, game: &crate::db::Game) -> Result<(), String> {
    ensure_sandbox_dirs(app_data, &game.id)?;
    crate::saves::migrate_sandbox_toggle(app_data, game, true).map(drop)
}

/// Starts the error, with the reason, when a title is opened while its saves are still outside
/// its sandbox.
pub const SAVES_LEFT_BEHIND: &str = "SAVES_LEFT_BEHIND";

pub(crate) fn left_behind_key(game_id: &str) -> String {
    format!("saves_left_behind:{game_id}")
}

/// Why a title's saves are still outside its sandbox, if they couldn't be brought along when
/// VNCove turned the sandbox on.
pub fn saves_left_behind(conn: &rusqlite::Connection, game_id: &str) -> Result<Option<String>, String> {
    crate::db::get_setting(conn, &left_behind_key(game_id)).map_err(|e| e.to_string())
}

/// Note why saves couldn't be brought along, or that nothing is left behind.
pub fn note_left_behind(conn: &rusqlite::Connection, game_id: &str, why: Option<&str>) -> Result<(), String> {
    let key = left_behind_key(game_id);
    match why {
        Some(why) => crate::db::set_setting(conn, &key, why),
        None => crate::db::delete_setting(conn, &key),
    }
    .map_err(|e| e.to_string())
}

/// Approximate disk usage of a sandbox tree (bytes).
pub fn sandbox_size_bytes(app_data: &Path, game_id: &str) -> u64 {
    GameFiles::sandbox(app_data, game_id).size(&sandbox_root(app_data, game_id))
}

/// Wine prefix path under sandbox.
pub fn wine_prefix(sandbox_root: &Path) -> PathBuf {
    sandbox_root.join("wineprefix")
}

/// Remove entire sandbox tree for a game (full delete).
pub fn purge_sandbox_for_game(app_data: &Path, game_id: &str) {
    let root = sandbox_root(app_data, game_id);
    let _ = GameFiles::sandbox(app_data, game_id).remove_dir_all(&root);
    #[cfg(windows)]
    crate::containment::forget(&root);
    crate::private_copy::remove(app_data, game_id);
}

/// Collect roots we are allowed to manage/delete under.
pub fn managed_roots(app_data: &Path, library_path: Option<&Path>) -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(lib) = library_path {
        if !lib.as_os_str().is_empty() {
            roots.push(lib.to_path_buf());
        }
    }
    roots.push(app_data.join("library"));
    roots.push(app_data.join("sandboxes"));
    roots
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use super::*;

    thread_local!(
        /// The home folder that this test's `reader_folder` gives. Another one is like another reader.
        pub(crate) static HOME: std::cell::RefCell<tempfile::TempDir> = std::cell::RefCell::new(tempfile::tempdir().unwrap());
    );

    #[test]
    fn app_identifier_matches_tauri_config() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        assert_eq!(conf["identifier"], APP_IDENTIFIER);
        assert!(default_app_data_dir().is_some_and(|d| d.ends_with(APP_IDENTIFIER)));
    }

    #[test]
    fn test_sandbox_path_helpers() {
        let app_data = PathBuf::from("/tmp/shelf_test");
        let game_id = "test_game_123";
        let root = sandbox_root(&app_data, game_id);
        assert_eq!(root, app_data.join("sandboxes").join(game_id));
        assert_eq!(sandbox_home(&root), root.join("home"));
        assert_eq!(sandbox_tmp(&root), root.join("tmp"));
        assert_eq!(wine_prefix(&root), root.join("wineprefix"));
    }

    #[test]
    fn test_ensure_sandbox_dirs_creates_structure() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path();
        let game_id = "game_abc";

        let root = ensure_sandbox_dirs(app_data, game_id).unwrap();
        assert!(root.is_dir());
        assert!(sandbox_home(&root).is_dir());
        assert!(sandbox_tmp(&root).is_dir());
        assert!(root.join("xdg-config").is_dir());
        assert!(root.join("xdg-data").is_dir());
        assert!(root.join("xdg-cache").is_dir());
    }

    #[test]
    fn test_launch_env_redirects_variables() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("sandbox_game");
        let env_pairs = launch_env(&root);
        let map: std::collections::HashMap<String, String> = env_pairs.into_iter().collect();

        assert_eq!(
            map.get("HOME").map(String::as_str),
            Some(root.join("home").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("USERPROFILE").map(String::as_str),
            Some(root.join("home").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("TMPDIR").map(String::as_str),
            Some(root.join("tmp").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("XDG_CONFIG_HOME").map(String::as_str),
            Some(root.join("xdg-config").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("XDG_DATA_HOME").map(String::as_str),
            Some(root.join("xdg-data").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("XDG_CACHE_HOME").map(String::as_str),
            Some(root.join("xdg-cache").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("APPDATA").map(String::as_str),
            Some(root.join("xdg-config").to_string_lossy().as_ref())
        );
        assert_eq!(
            map.get("LOCALAPPDATA").map(String::as_str),
            Some(root.join("xdg-data").to_string_lossy().as_ref())
        );
    }

    #[test]
    fn test_sandbox_size_and_purge() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path();
        let game_id = "purge_target";

        let root = ensure_sandbox_dirs(app_data, game_id).unwrap();
        let dummy_file = root.join("home").join("test_file.bin");
        fs::write(&dummy_file, vec![0u8; 1024]).unwrap();

        let size = sandbox_size_bytes(app_data, game_id);
        assert!(size >= 1024);

        purge_sandbox_for_game(app_data, game_id);
        assert!(!root.exists());
        assert_eq!(sandbox_size_bytes(app_data, game_id), 0);
    }

    #[test]
    fn existing_titles_are_sandboxed_once_with_their_saves() {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let conn = crate::db::init_db(&ad).unwrap();
        let title = |id: &str| crate::db::get_game(&conn, id).unwrap().unwrap();
        let folder = |id: &str, sandboxed| {
            let game = title(id);
            let engine = game.engine.parse().unwrap();
            crate::saves::get_save_dir_for_game(Path::new(&game.path), &engine, sandboxed, Some(&ad), id)
        };
        let copied = |id: &str| fs::read_to_string(folder(id, true).join("1-1-LT1.save")).ok();
        for (id, engine) in [("renpy", "renpy"), ("godot", "godot"), ("unity", "unity"), ("stuck", "renpy"), ("off", "renpy")] {
            let game = serde_json::from_value(serde_json::json!({
                "id": id, "title": id, "engine": engine, "path": ad.join("library").join(id), "status": "unread",
                "dev_status": "completed", "date_added": "", "play_time_secs": 0,
                "sandboxed": false, "block_network": false,
            }));
            crate::db::add_game(&conn, &game.unwrap()).unwrap();
            fs::create_dir_all(folder(id, false)).unwrap();
            fs::write(folder(id, false).join("1-1-LT1.save"), id).unwrap();
        }
        // Something is in the way of this title's sandbox.
        fs::create_dir_all(sandbox_root(&ad, "stuck").parent().unwrap()).unwrap();
        fs::write(sandbox_root(&ad, "stuck"), "").unwrap();

        contain_existing_titles(&conn, &ad).unwrap();
        for id in ["renpy", "godot", "unity"] {
            assert!(title(id).sandboxed && title(id).block_network);
            assert_eq!(copied(id).as_deref(), Some(id));
            assert!(folder(id, false).join("1-1-LT1.save").exists(), "a copy");
            assert_eq!(saves_left_behind(&conn, id), Ok(None));
        }
        assert!(title("stuck").sandboxed, "sandboxed all the same");
        assert!(saves_left_behind(&conn, "stuck").unwrap().is_some());

        // Each start tries again, for as long as it takes.
        contain_existing_titles(&conn, &ad).unwrap();
        assert!(saves_left_behind(&conn, "stuck").unwrap().is_some());
        fs::remove_file(sandbox_root(&ad, "stuck")).unwrap();
        let mut off = title("off");
        off.sandboxed = false;
        crate::db::update_game(&conn, &off).unwrap();
        contain_existing_titles(&conn, &ad).unwrap();
        assert_eq!(copied("stuck").as_deref(), Some("stuck"));
        assert_eq!(saves_left_behind(&conn, "stuck"), Ok(None));
        assert!(!title("off").sandboxed, "the reader's choice stays");
    }

    /// These tests make, change and delete saves, which must never be the reader's.
    #[test]
    fn no_test_finds_the_folders_of_whoever_runs_it() {
        let temp = tempfile::tempdir().unwrap();
        let ad = temp.path().canonicalize().unwrap();
        let real = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap());
        for engine in ["renpy", "unity", "godot"] {
            let path = ad.join("library").join(engine);
            let ctx = crate::cores::SaveCtx { game_id: "g", game_path: &path, sandboxed: false, app_data: Some(&ad) };
            let dirs = crate::cores::get_by_str(engine).save_dirs(&ctx);
            let outside: Vec<_> = dirs.iter().filter(|dir| !dir.starts_with(&ad)).collect();
            assert!(!outside.is_empty(), "{engine}");
            assert!(outside.iter().all(|dir| !dir.starts_with(&real) || dir.starts_with(std::env::temp_dir())), "{outside:?}");
        }
        assert!(!default_app_data_dir().unwrap().starts_with(real.join("Library")));
    }

    #[test]
    fn test_managed_roots() {
        let app_data = PathBuf::from("/data");
        let custom_lib = PathBuf::from("/custom/library");

        let roots = managed_roots(&app_data, Some(&custom_lib));
        assert!(roots.contains(&custom_lib));
        assert!(roots.contains(&app_data.join("library")));
        assert!(roots.contains(&app_data.join("sandboxes")));
    }
}
