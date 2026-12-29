//! Save files — shared FS ops + DTO. Engine-specific paths live in cores.

pub mod history;
pub mod spark_sync;
mod likely;
mod ownership;
mod places;
mod progress;
mod storage;
mod transfer;
pub use ownership::*;
pub use places::*;
pub use progress::*;
pub use storage::*;
pub use transfer::*;

use std::path::{Path, PathBuf};
use serde::{Serialize, Deserialize};
use chrono::Utc;
use walkdir::DirEntry;

use crate::game_files::GameFiles;
use crate::sandbox;
use crate::engine::Engine;
use spark_sync::Restored;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SaveInfo {
    pub name: String,
    pub path: String,
    pub modified: std::time::SystemTime,
    pub size_bytes: u64,
}

/// DTO matching frontend `SaveSlot`.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SaveSlot {
    pub id: String,
    pub game_id: String,
    pub slot_name: String,
    pub file_path: String,
    pub screenshot: Option<String>,
    pub timestamp: String,
    pub is_backup: bool,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub play_time_secs: Option<i64>,
    #[serde(default, alias = "renpy_slot_id")]
    pub load_slot_id: Option<String>,
    #[serde(default)]
    pub save_dir: Option<String>,
    #[serde(default)]
    pub page_name: Option<String>,
}

/// Aggregate response for the Saves UI.
#[derive(Debug, Serialize, Deserialize)]
pub struct SavesListing {
    pub slots: Vec<SaveSlot>,
    pub save_dirs: Vec<String>,
    pub engine: String,
    pub capabilities: crate::cores::CoreCapabilities,
    pub note: Option<String>,
    /// Where the newest live save was found. `None` when no live save has been found yet.
    #[serde(default)]
    pub save_location: Option<SaveLocation>,
}

/// Which kind of folder a save was found in. Ordered from the title's sandbox outwards, so
/// that the greater of two kinds is the one further from the sandbox.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SaveLocationKind {
    /// Inside the title's VNCove sandbox.
    Sandbox,
    /// Inside the title's install folder.
    GameFolder,
    /// Anywhere else, such as the engine's per-user folder on this computer.
    Host,
}

/// The folder that holds a title's newest live save, and what kind of folder it is.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct SaveLocation {
    pub kind: SaveLocationKind,
    pub path: String,
}

/// A save's date as text. The width is fixed so that sorting the text sorts the dates, down
/// to saves made in the same second.
pub fn mtime_to_rfc3339(modified: std::time::SystemTime) -> String {
    chrono::DateTime::<Utc>::from(modified).to_rfc3339_opts(chrono::SecondsFormat::Nanos, false)
}

pub fn list_saves_in_dir(files: &GameFiles, save_dir: &Path) -> Vec<SaveInfo> {
    list_saves_filtered(files, save_dir, |_| true)
}

pub fn list_saves_filtered(files: &GameFiles, save_dir: &Path, mut wanted: impl FnMut(&str) -> bool) -> Vec<SaveInfo> {
    let mut saves = Vec::new();
    for item in files.items(save_dir).into_iter().filter(|item| item.is_file()) {
        let name = item.name();
        let Some(meta) = wanted(&name).then(|| item.metadata().ok()).flatten() else { continue };
        saves.push(SaveInfo {
            name,
            path: item.path().to_string_lossy().into_owned(),
            modified: meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH),
            size_bytes: meta.len(),
        });
    }
    saves
}

/// What VNCove keeps in one of its own folders, such as a title's backups.
pub fn list_saves(own_dir: &Path) -> Vec<SaveInfo> {
    list_saves_in_dir(&GameFiles::default().and(own_dir), own_dir)
}

/// The folder beside a title's scripts where some engines keep saves too.
pub fn in_tree_saves(core: &dyn crate::cores::EngineCore, game_path: &Path) -> PathBuf {
    core.project_root(game_path).unwrap_or_else(|_| game_path.to_path_buf()).join("game").join("saves")
}

/// Resolve primary save dir via engine core (first candidate or default).
pub fn get_save_dir_for_game(
    game_path: &Path,
    engine: &Engine,
    sandboxed: bool,
    app_data: Option<&Path>,
    game_id: &str,
) -> PathBuf {
    let core = crate::cores::get(engine.clone());
    let ctx = crate::cores::SaveCtx {
        game_id,
        game_path,
        sandboxed,
        app_data,
    };
    let dirs = core.save_dirs(&ctx);
    dirs.into_iter()
        .next()
        .unwrap_or_else(|| in_tree_saves(core, game_path))
}

pub fn saves_to_slots(game_id: &str, saves: &[SaveInfo], is_backup: bool) -> Vec<SaveSlot> {
    saves
        .iter()
        .map(|s| {
            let ts = mtime_to_rfc3339(s.modified);
            let origin = storage::backup_origin(Path::new(&s.path)).filter(|_| is_backup).unwrap_or_default();
            let left = match &origin.place {
                Some(Place::Left(way)) => Some(way.clone()),
                _ => None,
            };
            SaveSlot {
                id: format!("{}:{}", if is_backup { "b" } else { "s" }, s.path),
                game_id: game_id.to_string(),
                slot_name: s.name.clone(),
                file_path: s.path.clone(),
                screenshot: None,
                timestamp: ts,
                is_backup,
                display_name: left.as_ref().map(|way| {
                    let name = storage::backed_up_name(Path::new(&s.path)).unwrap_or_else(|_| s.name.clone());
                    if way.is_empty() { name } else { format!("{way}/{name}") }
                }),
                kind: if left.is_some() { "file" } else if is_backup { "backup" } else { "other" }.into(),
                size_bytes: s.size_bytes,
                play_time_secs: None,
                load_slot_id: None,
                save_dir: left.or_else(|| Some(origin.folder?.to_string_lossy().into_owned())),
                page_name: None,
            }
        })
        .collect()
}

pub fn game_backup_dir(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("backups").join(game_id)
}

/// Classify a folder that holds saves against the title's sandbox root and install folder.
pub fn classify_save_dir(
    dir: &Path,
    sandbox_root: Option<&Path>,
    game_path: &Path,
) -> SaveLocationKind {
    let inside = |folder: &Path| GameFiles::default().and(folder).holds(dir);
    if sandbox_root.is_some_and(inside) {
        SaveLocationKind::Sandbox
    } else if inside(game_path) {
        SaveLocationKind::GameFolder
    } else {
        SaveLocationKind::Host
    }
}

/// Where the title last wrote a save, judged from the live saves that were discovered.
///
/// The sandbox only supplies environment variables, and an engine or launcher can ignore
/// them, so the saves themselves are the evidence. The newest live save decides: saves left
/// behind in another folder before the sandbox was switched on or off do not. When the newest
/// saves in two folders share a timestamp, the folder further from the sandbox wins, so a
/// tie never reports the sandbox. Ren'Py writes copies of one save to several folders within
/// milliseconds, so timestamps are compared by whole seconds here. Backups are ignored. Returns `None` when there is no live
/// save to judge from.
pub fn latest_save_location(
    slots: &[SaveSlot],
    sandbox_root: Option<&Path>,
    game_path: &Path,
) -> Option<SaveLocation> {
    fn written_at(slot: &SaveSlot) -> Option<i64> {
        chrono::DateTime::parse_from_rfc3339(&slot.timestamp)
            .ok()
            .map(|t| t.timestamp())
    }
    fn folder(slot: &SaveSlot) -> Option<PathBuf> {
        slot.save_dir
            .as_deref()
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| Path::new(&slot.file_path).parent().map(Path::to_path_buf))
            .filter(|dir| !dir.as_os_str().is_empty())
    }

    let located: Vec<(Option<i64>, PathBuf)> = slots
        .iter()
        .filter(|slot| !slot.is_backup)
        .filter_map(|slot| Some((written_at(slot), folder(slot)?)))
        .collect();
    let newest = located.iter().map(|(at, _)| *at).max()?;
    located
        .into_iter()
        .filter(|(at, _)| *at == newest)
        .map(|(_, dir)| SaveLocation {
            kind: classify_save_dir(&dir, sandbox_root, game_path),
            path: dir.to_string_lossy().into_owned(),
        })
        .max_by_key(|location| location.kind)
}

/// Largest thumbnail, and largest JSON file, read from a save.
pub(crate) const MAX_THUMBNAIL: u64 = 16 * 1024 * 1024;
const MAX_SAVE_JSON: u64 = 4 * 1024 * 1024;

/// The JSON a save or its sidecar file holds, if it is a plausible size.
pub(crate) fn read_save_json(from: impl std::io::Read) -> Option<serde_json::Value> {
    serde_json::from_slice(&crate::scanner::read_capped(from, MAX_SAVE_JSON)?).ok()
}

fn equal_streams(a: &mut impl std::io::Read, b: &mut impl std::io::Read) -> std::io::Result<bool> {
    let mut first = [0; 16384];
    let mut second = [0; 16384];
    loop {
        let n = a.read(&mut first)?;
        if n == 0 {
            return Ok(b.read(&mut second)? == 0);
        }
        b.read_exact(&mut second[..n])?;
        if first[..n] != second[..n] {
            return Ok(false);
        }
    }
}

/// Bring a title's saves along when its sandbox is switched on or off.
pub fn migrate_sandbox_toggle(
    app_data: &Path,
    game: &crate::db::Game,
    to_sandboxed: bool,
) -> Result<usize, String> {
    // The sandbox's folders too, though the title may have left it already.
    let sandboxed = |sandboxed| crate::db::Game { sandboxed, ..game.clone() };
    check_save_folders(&sandboxed(true), app_data)?;
    check_save_folders(&sandboxed(false), app_data)?;
    let (old, new) = (places(&sandboxed(!to_sandboxed), app_data).dirs, places(&sandboxed(to_sandboxed), app_data).dirs);
    // Those inside the title are used either way.
    let only = |dirs: &[PathBuf], others: &[PathBuf]| -> Vec<_> { dirs.iter().filter(|dir| !others.contains(dir)).cloned().collect() };
    switch_saves(app_data, game, &only(&old, &new), &only(&new, &old), to_sandboxed)
}

/// Bring the saves in `from` to `to`, whose first folder the title uses from now on.
fn switch_saves(app_data: &Path, game: &crate::db::Game, from: &[PathBuf], to: &[PathBuf], to_sandboxed: bool) -> Result<usize, String> {
    let (Some(src), Some(dst)) = (from.first(), to.first()) else { return Ok(0) };
    let sandboxed = |sandboxed| crate::db::Game { sandboxed, ..game.clone() };
    let files = places(&sandboxed(false), app_data).files;
    let backups = game_backup_dir(app_data, &game.id);
    let failed = |e: String| format!("Could not migrate saves from {} to {}: {e}", src.display(), dst.display());
    let core = crate::cores::get_by_str(&game.engine);
    if game.engine != "renpy" {
        let is_cache = |entry: &DirEntry| {
            entry.depth() == 1 && entry.file_type().is_dir() && core.makes_folder_again(&entry.file_name().to_string_lossy())
        };
        let none = Restored::new();
        return migrate_save_files(&files, from, to, &backups, |entry| !is_cache(entry), &none, &none)
            .map(|moved| moved.copied)
            .map_err(failed);
    }
    // Each place has a history of its own.
    let mut restored = history::restored(&sandboxed(false), app_data)?;
    for (path, at) in history::restored(&sandboxed(true), app_data)? {
        restored.entry(path).and_modify(|known| *known = at.max(*known)).or_insert(at);
    }
    let mut removed = history::removed(&sandboxed(false), app_data)?;
    for (path, at) in history::removed(&sandboxed(true), app_data)? {
        removed.entry(path).and_modify(|known| *known = at.max(*known)).or_insert(at);
    }
    // Ren'Py opens the newest copy of a slot, and looks in `sync` too.
    let with_sync = |dirs: &[PathBuf]| -> Vec<_> { dirs.iter().flat_map(|dir| [dir.clone(), dir.join("sync")]).collect() };
    // Its progress is signed for the place it was made in, so only its slots move.
    let is_slot = |entry: &DirEntry| entry.file_type().is_file() && core.is_slot_file(&entry.file_name().to_string_lossy());
    let moved = migrate_save_files(&files, &with_sync(from), &with_sync(to), &backups, is_slot, &restored, &removed)
        .map_err(failed)?;
    history::note_restored(&sandboxed(to_sandboxed), app_data, &moved.restored)?;
    history::note_removed(&sandboxed(to_sandboxed), app_data, &moved.removed)?;
    Ok(moved.copied)
}

/// Add the slots `dst` doesn't have. Never moves persistent between signing contexts or
/// replaces a slot: at launch both folders are the title's, and Ren'Py opens the newer copy.
pub fn seed_renpy_slots(files: &GameFiles, src: &Path, dst: &Path) -> Result<usize, String> {
    if src == dst || !files.is_dir(src) {
        return Ok(0);
    }
    files.create_dir_all(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
    let mut count = 0;
    for info in list_saves_filtered(files, src, |name| name.ends_with(".save")) {
        if files.copy_if_new(Path::new(&info.path), &dst.join(&info.name)).map_err(|e| e.to_string())? {
            count += 1;
        }
    }
    Ok(count)
}

#[derive(Debug, Default)]
struct Moved {
    copied: usize,
    /// Saves a restore had put back, in the folder they are used from now.
    restored: Restored,
    /// Slots that stay removed, where they would be now.
    removed: Restored,
}

/// Back up each of these versions of a save, unless one of `kept` holds the same.
fn keep_versions<'a>(
    files: &GameFiles,
    versions: impl IntoIterator<Item = &'a PathBuf>,
    kept: &mut Vec<PathBuf>,
    origin: &storage::Origin,
    backups: &Path,
) -> Result<(), String> {
    for path in versions {
        let mut known = false;
        for other in kept.iter() {
            known = known || same_file_contents(files, path, other)?;
        }
        if !known {
            kept.push(storage::keep_backup(files, path, origin, backups)?);
        }
    }
    Ok(())
}

/// Bring saves to the folder a title uses from now on. Where versions of a save differ, the one
/// the reader chose last is used, by playing or by a restore, and the others become backups they
/// can restore. If nothing tells them apart, the one in use until now stays in use. A slot that a
/// restore removed goes on the other side too, unless it was saved there since. That also holds for
/// one removed on the side it would move to, when a move is tried again.
///
/// The first folder on each side is the one in use, and lies outside the game. An engine may also read copies in the others.
/// Folders in them are searched as well, if `wanted`, and files elsewhere are left alone.
fn migrate_save_files(
    files: &GameFiles,
    from: &[PathBuf],
    to: &[PathBuf],
    backups: &Path,
    wanted: impl Fn(&DirEntry) -> bool,
    restored: &Restored,
    removed: &Restored,
) -> Result<Moved, String> {
    let dst = &to[0];
    let mut moved = Moved::default();
    let with_backups = files.clone().and(backups);
    let restored_at = |path: &Path| files.real(path).ok().and_then(|path| restored.get(&path).copied());
    let removed_at = |dir: &PathBuf, name: &Path| files.real(dir).ok().and_then(|dir| removed.get(&dir.join(name)).copied());
    let mut names = std::collections::BTreeSet::new();
    for dir in from {
        names.extend(find_saves(files, dir, &wanted).map_err(|e| format!("{}: {e}", dir.display()))?);
    }
    for name in names {
        let main = dst.join(&name);
        let home = main.parent().ok_or("Invalid save name")?;
        files.create_dir_all(home).map_err(|e| format!("{}: {e}", home.display()))?;
        let mut versions = Vec::new();
        for path in from.iter().chain(to).map(|dir| dir.join(&name)).filter(|path| files.exists(path)) {
            let modified = files.metadata(&path).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
            versions.push((path, modified));
        }
        let chosen_at = |(path, modified): &(PathBuf, std::time::SystemTime)| restored_at(path).map_or(*modified, |at| at.max(*modified));
        // Of equal ones `max_by_key` takes the last, so look at the ones in use last.
        let Some((best, modified)) = versions.iter().rev().max_by_key(|version| chosen_at(version)) else { continue };
        let folder = files.real(home).map_err(|e| format!("{}: {e}", home.display()))?;
        let way: Vec<_> = name.parent().into_iter().flatten().map(|part| part.to_string_lossy()).collect();
        let origin = storage::Origin { folder: Some(folder), place: Some(Place::Home(way.join("/"))), name: None };
        let paths = versions.iter().map(|(path, _)| path);
        let gone = to.iter().filter_map(|dir| removed_at(dir, &name)).max();
        let is_there = to.iter().any(|dir| files.exists(&dir.join(&name)));
        if !is_there && gone.is_some_and(|at| at >= chosen_at(&(best.clone(), *modified))) {
            // It may never have been there, so the reader has to be able to find it. Once is enough.
            let is_same = |backup: &SaveInfo| storage::backed_up_name(Path::new(&backup.path)).is_ok_and(|known| Path::new(&known) == name);
            let mut kept: Vec<_> = list_saves(backups).iter().filter(|backup| is_same(backup)).map(|b| PathBuf::from(&b.path)).collect();
            keep_versions(&with_backups, paths, &mut kept, &origin, backups)?;
            continue;
        }
        keep_versions(&with_backups, paths, &mut vec![best.clone()], &origin, backups)?;
        for path in to.iter().map(|dir| dir.join(&name)) {
            let there = versions.iter().find(|(known, _)| *known == path);
            if path != *best && (there.is_some() || path == main) {
                if there.is_some() && same_file_contents(files, best, &path)? {
                    // Ren'Py and Continue go by the date.
                    files.date(&path, *modified).map_err(|e| format!("{}: {e}", path.display()))?;
                } else {
                    files.copy(best, &path).map_err(|e| e.to_string())?;
                    moved.copied += usize::from(path == main);
                }
            }
            if let Some(at) = restored_at(best).filter(|_| files.exists(&path)) {
                moved.restored.insert(path, at);
            }
        }
    }
    let folders: Vec<_> = from.iter().filter_map(|dir| files.real(dir).ok()).collect();
    for (path, gone) in removed {
        let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else { continue };
        if !folders.iter().any(|dir| dir == folder) || from.iter().any(|dir| files.exists(&dir.join(name))) {
            continue;
        }
        let there: Vec<_> = to.iter().map(|dir| dir.join(name)).filter(|path| files.exists(path)).collect();
        let mut saved_since = false;
        for path in &there {
            let modified = files.metadata(path).and_then(|m| m.modified()).map_err(|e| e.to_string())?;
            saved_since |= restored_at(path).map_or(modified, |at| at.max(modified)) > *gone;
        }
        if saved_since {
            continue;
        }
        let folder = files.real(dst).map_err(|e| format!("{}: {e}", dst.display()))?;
        let place = folder.join(name);
        let origin = storage::Origin { folder: Some(folder), place: Some(Place::Home(String::new())), name: None };
        keep_versions(&with_backups, &there, &mut Vec::new(), &origin, backups)?;
        for path in &there {
            files.remove_file(path).map_err(|e| e.to_string())?;
        }
        let known = removed.get(&place).copied().unwrap_or(*gone);
        moved.removed.insert(place, known.max(*gone));
    }
    Ok(moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Game;
    use std::fs;

    mod backups;
    mod journey;
    mod order;
    mod safety;
    mod spark;
    mod updates;

    /// Both folders of a test, as a title's own.
    fn both(a: &Path, b: &Path) -> GameFiles {
        GameFiles::default().and(a).and(b)
    }

    fn move_saves(from: &Path, to: &Path, backups: &Path) -> Result<usize, String> {
        let one = |dir: &Path| [dir.to_path_buf()];
        migrate_save_files(&both(from, to).and(backups), &one(from), &one(to), backups, |_| true, &Restored::new(), &Restored::new())
            .map(|moved| moved.copied)
    }

    #[test]
    fn live_progress_import_is_restorable_and_repeatable() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let live = root.join("live");
        fs::create_dir(&live).unwrap();
        fs::write(live.join("1-1-LT1.save"), b"original").unwrap();
        fs::write(live.join("notes.txt"), b"ignore").unwrap();
        let archive = root.join("progress.zip");
        export_game_progress(root, "a", "Game", "renpy", false, &Places::at("renpy", GameFiles::default().and(&live), vec![live.clone()]), &archive).unwrap();
        fs::write(live.join("1-1-LT1.save"), b"current").unwrap();
        for _ in 0..2 {
            import_game_progress(root, "b", "Game", "renpy", false, &archive).unwrap();
        }
        let backups = list_saves(&game_backup_dir(root, "b"));
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(live.join("1-1-LT1.save")).unwrap(), b"current");
        restore_save(&GameFiles::default().and(root), Path::new(&backups[0].path), &live).unwrap();
        assert_eq!(fs::read(live.join("1-1-LT1.save")).unwrap(), b"original");
    }

    #[test]
    fn test_export_and_import_progress_sandboxed() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_id = "test_sb_export";

        let root = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();
        let fake_save = root.join("home").join("save1.dat");
        fs::write(&fake_save, b"save_bytes_test").unwrap();

        let zip_dest = temp.path().join("progress.zip");
        export_game_progress(
            &app_data,
            game_id,
            "My Sandboxed Game",
            "renpy",
            true,
            &Places::at("renpy", GameFiles::default(), vec![]),
            &zip_dest,
        )
        .unwrap();

        assert!(zip_dest.exists());

        // Import into another game ID
        let target_game_id = "test_sb_imported";
        import_game_progress(&app_data, target_game_id, "My Sandboxed Game", "renpy", true, &zip_dest).unwrap();

        let imported = list_saves(&game_backup_dir(&app_data, target_game_id));
        assert_eq!(imported.len(), 1);
        assert_eq!(fs::read(&imported[0].path).unwrap(), b"save_bytes_test");
        assert!(!sandbox::sandbox_root(&app_data, target_game_id).exists());
    }

    fn sample_game(root: &Path, id: &str) -> Game {
        Game {
            id: id.into(),
            title: "Source".into(),
            path: root.join(id).to_string_lossy().into(),
            engine: "renpy".into(),
            cover_image: None,
            vndb_id: None,
            status: "playing".into(),
            dev_status: "released".into(),
            rating: None,
            notes: None,
            date_added: "2026-01-01".into(),
            last_played: None,
            play_time_secs: 0,
            version: Some("1.0".into()),
            itch_url: None,
            patreon_url: None,
            vndb_rating: None,
            vndb_description: None,
            developer: None,
            publishers: None,
            vndb_length: None,
            vndb_relations: None,
            sandboxed: true,
            missing_build: false,
            managed_install: false,
            block_network: false,
            renpy_sdk: None,
            override_annoyances: false,
            a11y_tts: false,
            a11y_fonts: false,
            a11y_translate: false,
            auto_extract_art: false,
            auto_extract_music: false,
            pinned_runtime: None,
            last_sdk: None,
            last_update_check_at: None,
            tweaks: None,
            keep_old_versions: None,
            route_tracking_mode: None,
            length_override_minutes: None,
            script_length_minutes: None,
            script_word_count: None,
            progress_offset_minutes: None,
            route_spoiler_policy: None,
            tags: vec![],
        }
    }

    #[test]
    fn test_migrate_saves_and_sandbox() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let src_id = "src_game";
        let tgt_id = "tgt_game";

        let src_root = sandbox::ensure_sandbox_dirs(&app_data, src_id).unwrap();
        fs::write(src_root.join("home").join("file.txt"), b"sandbox_content").unwrap();

        let src_game = sample_game(temp.path(), src_id);
        let tgt_game = sample_game(temp.path(), tgt_id);

        let summary = copy_saves_between_games(&app_data, &src_game, &tgt_game).unwrap();
        let tgt_root = sandbox::sandbox_root(&app_data, tgt_id);
        assert!(tgt_root.join("home").join("file.txt").exists());
        assert_eq!(
            fs::read(tgt_root.join("home").join("file.txt")).unwrap(),
            b"sandbox_content"
        );
        assert_eq!(summary.saves_copied, 0);
    }

    #[test]
    fn test_migrate_sandbox_toggle() {
        let temp = tempfile::tempdir().unwrap();
        let sandbox = temp.path().join("sandbox");
        let host = temp.path().join("host");
        fs::create_dir(&sandbox).unwrap();
        fs::write(sandbox.join("1-1.save"), b"sandboxed save").unwrap();
        let backups = temp.path().join("backups");

        assert_eq!(move_saves(&sandbox, &host, &backups).unwrap(), 1);
        assert_eq!(fs::read(host.join("1-1.save")).unwrap(), b"sandboxed save");
        fs::write(host.join("1-1.save"), b"updated host save").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
        fs::File::options().write(true).open(host.join("1-1.save")).unwrap().set_modified(later).unwrap();

        assert_eq!(move_saves(&host, &sandbox, &backups).unwrap(), 1);
        assert_eq!(
            fs::read(sandbox.join("1-1.save")).unwrap(),
            b"updated host save"
        );

        let blocked = temp.path().join("blocked");
        fs::write(&blocked, b"not a directory").unwrap();
        assert!(move_saves(&sandbox, &blocked, &backups).is_err());
    }

    const OLDER: &str = "2026-11-30T10:00:00+00:00";
    const NEWER: &str = "2026-12-01T10:00:00+00:00";

    /// A sandboxed title's folders, laid out under one temp directory: the app data folder
    /// with the title's sandbox, a stand-in for the host's per-user folder, and the install.
    struct TitleDirs {
        _temp: tempfile::TempDir,
        app_data: PathBuf,
        sandbox_root: PathBuf,
        sandbox_saves: PathBuf,
        host_saves: PathBuf,
        game_path: PathBuf,
    }

    fn title_dirs(game_id: &str) -> TitleDirs {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let sandbox_root = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();
        let sandbox_saves = sandbox::sandbox_home(&sandbox_root)
            .join("userdata")
            .join("Copper Station");
        let host_saves = temp
            .path()
            .join("host_home")
            .join("userdata")
            .join("Copper Station");
        let game_path = temp.path().join("installs").join("Copper Station");
        fs::create_dir_all(&game_path).unwrap();
        TitleDirs {
            _temp: temp,
            app_data,
            sandbox_root,
            sandbox_saves,
            host_saves,
            game_path,
        }
    }

    /// Write a save file into `dir` and describe it the way an engine core would.
    fn slot_in(dir: &Path, name: &str, timestamp: &str) -> SaveSlot {
        fs::create_dir_all(dir).unwrap();
        let file = dir.join(name);
        fs::write(&file, b"save").unwrap();
        SaveSlot {
            id: format!("s:{}", file.display()),
            game_id: "title".into(),
            slot_name: name.into(),
            file_path: file.to_string_lossy().into_owned(),
            screenshot: None,
            timestamp: timestamp.into(),
            is_backup: false,
            display_name: None,
            kind: "other".into(),
            size_bytes: 4,
            play_time_secs: None,
            load_slot_id: None,
            save_dir: Some(dir.to_string_lossy().into_owned()),
            page_name: None,
        }
    }

    fn location(kind: SaveLocationKind, dir: &Path) -> Option<SaveLocation> {
        Some(SaveLocation {
            kind,
            path: dir.to_string_lossy().into_owned(),
        })
    }

    #[test]
    fn save_location_is_the_sandbox_when_the_newest_save_is_inside_it() {
        let dirs = title_dirs("title");
        // A save left on the host before the sandbox was switched on does not count.
        let slots = [
            slot_in(&dirs.host_saves, "old.json", OLDER),
            slot_in(&dirs.sandbox_saves, "save.json", NEWER),
        ];

        assert_eq!(
            latest_save_location(&slots, Some(&dirs.sandbox_root), &dirs.game_path),
            location(SaveLocationKind::Sandbox, &dirs.sandbox_saves)
        );
    }

    #[test]
    fn save_location_is_the_host_when_a_sandboxed_title_wrote_outside_its_sandbox() {
        let dirs = title_dirs("title");
        // The sandbox exists, but the title ignored it and wrote to the host folder.
        let only_host = [slot_in(&dirs.host_saves, "save.json", NEWER)];
        assert_eq!(
            latest_save_location(&only_host, Some(&dirs.sandbox_root), &dirs.game_path),
            location(SaveLocationKind::Host, &dirs.host_saves)
        );

        // An older save inside the sandbox does not outweigh a newer one on the host.
        let both = [
            slot_in(&dirs.sandbox_saves, "old.json", OLDER),
            slot_in(&dirs.host_saves, "save.json", NEWER),
        ];
        assert_eq!(
            latest_save_location(&both, Some(&dirs.sandbox_root), &dirs.game_path),
            location(SaveLocationKind::Host, &dirs.host_saves)
        );
    }

    #[test]
    fn save_location_is_the_game_folder_for_saves_kept_beside_the_game() {
        let dirs = title_dirs("title");
        let in_tree = dirs.game_path.join("save");
        let slots = [slot_in(&in_tree, "file1.rpgsave", NEWER)];

        assert_eq!(
            latest_save_location(&slots, Some(&dirs.sandbox_root), &dirs.game_path),
            location(SaveLocationKind::GameFolder, &in_tree)
        );
    }

    #[test]
    fn save_location_is_unknown_until_a_live_save_is_found() {
        let dirs = title_dirs("title");
        assert_eq!(
            latest_save_location(&[], Some(&dirs.sandbox_root), &dirs.game_path),
            None
        );

        // A backup is VNCove's own copy, so it says nothing about where the title writes.
        let mut backup = slot_in(
            &game_backup_dir(&dirs.app_data, "title"),
            "1764583200_save.json",
            NEWER,
        );
        backup.is_backup = true;
        assert_eq!(
            latest_save_location(&[backup], Some(&dirs.sandbox_root), &dirs.game_path),
            None
        );
    }

    #[test]
    fn save_location_does_not_report_the_sandbox_on_a_timestamp_tie() {
        let dirs = title_dirs("title");
        let slots = [
            slot_in(&dirs.host_saves, "save.json", NEWER),
            slot_in(&dirs.sandbox_saves, "save.json", NEWER),
        ];

        assert_eq!(
            latest_save_location(&slots, Some(&dirs.sandbox_root), &dirs.game_path),
            location(SaveLocationKind::Host, &dirs.host_saves)
        );
    }

    #[test]
    fn save_location_falls_back_to_the_folder_of_the_save_file() {
        let dirs = title_dirs("title");
        let mut slot = slot_in(&dirs.sandbox_saves, "save.json", NEWER);
        slot.save_dir = None;

        assert_eq!(
            latest_save_location(&[slot], Some(&dirs.sandbox_root), &dirs.game_path),
            location(SaveLocationKind::Sandbox, &dirs.sandbox_saves)
        );
    }

    #[test]
    fn save_dir_in_another_titles_sandbox_is_not_this_titles_sandbox() {
        let dirs = title_dirs("title");
        let neighbour = sandbox::ensure_sandbox_dirs(&dirs.app_data, "title_2").unwrap();

        assert_eq!(
            classify_save_dir(&dirs.sandbox_root, Some(&dirs.sandbox_root), &dirs.game_path),
            SaveLocationKind::Sandbox
        );
        assert_eq!(
            classify_save_dir(
                &sandbox::sandbox_home(&neighbour),
                Some(&dirs.sandbox_root),
                &dirs.game_path
            ),
            SaveLocationKind::Host
        );
        // Without an app data folder there is no sandbox to be inside.
        assert_eq!(
            classify_save_dir(&dirs.sandbox_root, None, &dirs.game_path),
            SaveLocationKind::Host
        );
    }

    #[test]
    fn save_location_serializes_with_the_kind_names_the_frontend_expects() {
        let kinds = [
            (SaveLocationKind::Sandbox, "sandbox"),
            (SaveLocationKind::GameFolder, "game_folder"),
            (SaveLocationKind::Host, "host"),
        ];
        for (kind, name) in kinds {
            let json = serde_json::to_value(SaveLocation {
                kind,
                path: "saves".into(),
            })
            .unwrap();
            assert_eq!(json, serde_json::json!({ "kind": name, "path": "saves" }));
        }
    }
}
