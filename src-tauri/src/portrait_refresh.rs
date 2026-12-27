//! Refresh the local cast when a title is opened or closes. File I/O runs
//! on a worker without holding the SQLite mutex.
use crate::game_files::chosen;
use crate::{app_data, art, cast, cores, db, engine_from_str, with_db, AppState};
use rusqlite::{params, Connection};
use std::path::Path;
use tauri::{AppHandle, State};

#[cfg(test)]
fn scan(game: &db::Game, data: &Path) -> Result<Vec<db::GameCharacter>, String> {
    let core = cores::get(engine_from_str(&game.engine));
    core.extract_characters(
        &cores::SaveCtx::of(game, data),
        &[art::gallery_dir(data, &game.id)],
        Some(&art::portrait_cache_dir(data, &game.id)),
    )
}

fn apply(
    conn: &Connection,
    game: &db::Game,
    before: &[db::GameCharacter],
    scanned: &[db::GameCharacter],
) -> rusqlite::Result<bool> {
    let tx = conn.unchecked_transaction()?;
    let mut changed = false;
    let fresh: std::collections::HashMap<_, _> = scanned.iter().map(|c| (&c.id, c)).collect();
    let verified = scanned.iter().any(|c| c.role != "protagonist" && c.is_met);
    for old in before.iter().filter(|c| cast::is_local_scan(c)) {
        let Some(new) = fresh.get(&old.id) else { continue };
        if new.name != old.name { continue; }
        // A reader edit takes priority. An older scan did not distinguish
        // automatic and manual marks, so retain its value for recovery.
        changed |= tx.execute(
            "UPDATE game_characters SET image_url=coalesce(?1,image_url), notes=?2,
               legacy_met=CASE WHEN ?10 THEN coalesce(legacy_met,is_met) ELSE legacy_met END,
               dialogue_verified=max(dialogue_verified,?10),
               is_met=coalesce(met_override, CASE WHEN ?10 AND dialogue_verified=0
                   THEN ?11 ELSE max(is_met,?11) END)
             WHERE id=?3 AND game_id=?4 AND vndb_id IS NULL AND name=?5
               AND image_url IS ?6 AND notes IS ?7
               AND EXISTS (SELECT 1 FROM games WHERE id=?4 AND path=?8 AND engine=?9)
               AND ((?1 IS NOT NULL AND image_url IS NOT ?1) OR notes IS NOT ?2
                 OR (?10 AND dialogue_verified=0) OR (?11 AND NOT is_met AND met_override IS NULL))",
            params![new.image_url, new.notes, old.id, game.id, old.name, old.image_url, old.notes,
                game.path, game.engine, verified, new.is_met],
        )? > 0;
    }
    // A new game version or a more complete parser can introduce speakers.
    // Recheck the live rows so a reader edit or deletion during the scan wins.
    let current = db::list_game_characters(&tx, &game.id)?;
    let lead = cast::placeholder_pair(&current, scanned);
    for (index, new) in scanned.iter().enumerate().filter(|(_, row)| cast::is_local_scan(row)) {
        if lead.is_some_and(|(_, placeholder)| placeholder == index) {
            continue;
        }
        if before.iter().any(|c| c.id == new.id) || current.iter().any(|c| c.id == new.id) {
            continue;
        }
        let mut matches = current.iter().filter(|c| !cast::is_local_scan(c) && cast::same_person(c, new));
        if let Some(existing) = matches.next() {
            if matches.next().is_none() && new.is_met && existing.vndb_id.is_some() {
                changed |= tx.execute(
                    "UPDATE game_characters SET is_met=1 WHERE id=?1 AND is_met=0 AND met_override IS NULL",
                    [&existing.id],
                )? > 0;
            }
            continue;
        }
        db::upsert_game_character(&tx, new)?;
        tx.execute("UPDATE game_characters SET dialogue_verified=?1, source_aliases=?2 WHERE id=?3",
            params![verified, new.aliases.as_deref().unwrap_or(""), new.id])?;
        changed = true;
    }
    tx.commit()?;
    Ok(changed)
}

pub(crate) type Progress = tauri::ipc::Channel<(String, usize, usize)>;

// Serialize heavy decodes. A second window rechecks the persisted key after waiting.
pub(crate) static SCAN_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Deterministic 64-bit FNV-1a hasher so `scan_key` is stable across app restarts
/// (unlike `DefaultHasher`, which is randomly seeded per process).
struct FnvHasher(u64);

impl FnvHasher {
    fn new() -> Self {
        Self(0xcbf29ce484222325)
    }
}

impl std::hash::Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }
}

fn scan_key(game: &db::Game, data: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut key = FnvHasher::new();
    // Bump when portrait or encounter rules change.
    let core = cores::get(engine_from_str(&game.engine));
    let ctx = cores::SaveCtx::of(game, data);
    let root = core.project_root(ctx.game_path).unwrap_or_else(|_| ctx.game_path.to_owned());
    let gallery = art::gallery_dir(data, &game.id);
    (6u8, &game.engine, &game.version, &root).hash(&mut key);
    let saves = core.character_save_files(&ctx);
    let files = ctx.files_with(&core.save_dirs(&ctx)).and(&gallery);
    for file in saves.into_iter().chain([gallery, root.clone(), root.join("game")]) {
        file.hash(&mut key);
        if let Ok(meta) = files.metadata(&file) {
            let mtime = meta.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| (d.as_secs(), d.subsec_nanos()));
            (meta.len(), mtime).hash(&mut key);
        }
    }
    format!("{:016x}", key.finish())
}

fn persist(conn: &Connection, game: &db::Game, before: &[db::GameCharacter],
           scanned: &[db::GameCharacter], key: &str) -> rusqlite::Result<bool> {
    let Some(current) = db::get_game(conn, &game.id)? else { return Ok(false) };
    if current.path != game.path || current.engine != game.engine || current.version != game.version {
        return Ok(false);
    }
    let mut changed = false;
    if !scanned.is_empty() {
        if before.iter().any(cast::is_local_scan) {
            changed = apply(conn, game, before, scanned)?;
        } else {
            let existing = db::list_game_characters(conn, &game.id)?;
            let merged = cast::merge_cast(existing, scanned.to_vec());
            let verified = scanned.iter().any(|c| c.role != "protagonist" && c.is_met);
            db::save_cast_with_redirects(conn, &game.id, &merged, &Default::default(), verified)?;
            changed = true;
        }
    }
    conn.execute("UPDATE games SET cast_scan_key=?1 WHERE id=?2", params![key, game.id])?;
    Ok(changed)
}

pub(crate) async fn refresh(game_id: String, app: AppHandle, state: &State<'_, AppState>,
    progress: Option<Progress>) -> Result<bool, String> {
    let _guard = match SCAN_LOCK.try_lock() {
        Ok(guard) => guard,
        Err(_) => {
            if let Some(ref channel) = progress {
                let _ = channel.send(("Waiting for active scan".to_owned(), 0, 0));
            }
            SCAN_LOCK.lock().await
        }
    };
    let snapshot = with_db(state, |conn| {
        let Some(game) = db::get_game(conn, &game_id).map_err(|e| e.to_string())? else { return Ok(None) };
        if !cores::get(engine_from_str(&game.engine)).capabilities().character_scan {
            return Ok(None);
        }
        let before = db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())?;
        let key: Option<String> = conn.query_row("SELECT cast_scan_key FROM games WHERE id=?1",
            [&game_id], |r| r.get(0)).map_err(|e| e.to_string())?;
        Ok(Some((game, before, key)))
    })?;
    let Some((game, before, previous)) = snapshot else { return Ok(false) };
    let data = app_data(&app)?;
    let result = tokio::task::spawn_blocking(move || {
        let core = cores::get(engine_from_str(&game.engine));
        let path = Path::new(&game.path);
        if !chosen::exists(path) { return Ok(None); }
        let ctx = cores::SaveCtx::of(&game, &data);
        let gallery = art::gallery_dir(&data, &game.id);
        let key = scan_key(&game, &data);
        if progress.is_some() && previous.as_ref() == Some(&key) || core.has_protected_archives(path) {
            return Ok(None);
        }
        let cache = art::portrait_cache_dir(&data, &game.id);
        let rows = if let Some(channel) = progress {
            core.extract_characters_with_progress(&ctx, &[gallery], Some(&cache),
                &|stage, done, total| { let _ = channel.send((stage.to_owned(), done, total)); })?.characters
        } else {
            core.extract_characters(&ctx, &[gallery], Some(&cache))?
        };
        Ok::<_, String>(Some((game, rows, key)))
    }).await.map_err(|e| e.to_string())??;
    let Some((game, scanned, key)) = result else { return Ok(false) };
    with_db(state, |conn| persist(conn, &game, &before, &scanned, &key).map_err(|e| e.to_string()))
}

#[tauri::command]
pub(crate) async fn ensure_character_scan(
    game_id: String, app: AppHandle, state: State<'_, AppState>, on_progress: Progress,
) -> Result<bool, String> {
    refresh(game_id, app, &state, Some(on_progress)).await
}

#[tauri::command]
pub(crate) async fn refresh_played_portraits(
    game_id: String, app: AppHandle, state: State<'_, AppState>,
) -> Result<bool, String> {
    refresh(game_id, app, &state, None).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(data: &Path, path: &Path) -> (Connection, db::Game) {
        let conn = db::init_db(data).unwrap();
        conn.execute(
            "INSERT INTO games(id,title,path,engine) VALUES('probe','Test',?1,'renpy')",
            [path.to_str().unwrap()],
        )
        .unwrap();
        let game = db::get_game(&conn, "probe").unwrap().unwrap();
        (conn, game)
    }

    #[test]
    fn automatic_scan_repairs_prior_scene_marks_once_and_honors_manual_marks() {
        let tmp = tempfile::tempdir().unwrap();
        let (conn, game) = setup(tmp.path(), tmp.path());
        for id in ["future", "speaker", "manual"] {
            conn.execute("INSERT INTO game_characters(id,game_id,name,is_met,legacy_met,notes)
                VALUES ('probe-local-'||?1,'probe',?1,1,1,'Met: Scene start')", [id]).unwrap();
        }
        db::set_character_met(&conn, "probe-local-manual", true).unwrap();
        let before = db::list_game_characters(&conn, "probe").unwrap();
        let mut rows = before.clone();
        for row in &mut rows {
            row.is_met = row.name == "speaker";
            row.notes = Some("Progress: Save dialogue".into());
        }
        assert!(persist(&conn, &game, &before, &rows, "first").unwrap());
        let after = db::list_game_characters(&conn, "probe").unwrap();
        for row in &after {
            assert_eq!(row.is_met, row.name != "future");
        }
        // Older dialogue can roll out of recent saves after more play.
        for row in &mut rows { row.is_met = row.name == "future"; }
        assert!(persist(&conn, &game, &after, &rows, "second").unwrap());
        assert!(db::list_game_characters(&conn, "probe").unwrap().iter().all(|row| row.is_met));
    }

    #[test]
    fn refresh_adds_new_speakers_without_replacing_existing_cards() {
        let tmp = tempfile::tempdir().unwrap();
        let (conn, game) = setup(tmp.path(), tmp.path());
        conn.execute("INSERT INTO game_characters(id,game_id,name,user_notes)
            VALUES ('probe-local-a','probe','Aria','kept')", []).unwrap();
        let before = db::list_game_characters(&conn, "probe").unwrap();
        let mut rows = before.clone();
        let mut added = rows[0].clone();
        added.id = "probe-local-b".into();
        added.name = "Bryn".into();
        added.user_notes = None;
        rows.push(added);
        assert!(persist(&conn, &game, &before, &rows, "first").unwrap());
        let after = db::list_game_characters(&conn, "probe").unwrap();
        assert_eq!(after.len(), 2);
        assert!(after.iter().any(|row| row.name == "Aria" && row.user_notes.as_deref() == Some("kept")));
        assert!(!persist(&conn, &game, &after, &rows, "second").unwrap());
    }

    #[test]
    fn scan_key_changes_when_a_save_is_added() {
        let tmp = tempfile::tempdir().unwrap();
        let (_conn, game) = setup(tmp.path(), tmp.path());
        let root = tmp.path();
        let saves = root.join("game/saves");
        std::fs::create_dir_all(&saves).unwrap();
        let key = scan_key(&game, root);
        assert_eq!(key, scan_key(&game, root));
        std::fs::write(saves.join("1.save"), b"save").unwrap();
        assert_ne!(key, scan_key(&game, root));
    }

    #[test]
    fn applies_only_current_local_portraits_without_replacing_reader_data() {
        let tmp = tempfile::tempdir().unwrap();
        let (conn, game) = setup(tmp.path(), tmp.path());
        for id in ["probe-local-a", "probe-local-b", "manual", "probe-local-c"] {
            conn.execute(
                "INSERT INTO game_characters(id,game_id,name,image_url,user_notes,is_met)
                VALUES(?1,'probe',?1,'old','reader',1)",
                [id],
            )
            .unwrap();
        }
        let before = db::list_game_characters(&conn, "probe").unwrap();
        let mut scanned = before.clone();
        for c in &mut scanned {
            c.image_url = (c.id != "probe-local-c").then(|| "new".into());
            c.user_notes = None;
            c.is_met = false;
        }
        conn.execute(
            "UPDATE game_characters SET image_url='edited' WHERE id='probe-local-b'",
            [],
        )
        .unwrap();
        assert!(apply(&conn, &game, &before, &scanned).unwrap());
        assert!(!apply(&conn, &game, &before, &scanned).unwrap());
        for row in db::list_game_characters(&conn, "probe").unwrap() {
            let expected = match row.id.as_str() {
                "probe-local-a" => "new",
                "probe-local-b" => "edited",
                _ => "old",
            };
            assert_eq!(row.image_url.as_deref(), Some(expected));
            assert_eq!(row.user_notes.as_deref(), Some("reader"));
            assert!(row.is_met);
        }
    }

    #[test]
    #[ignore = "requires a disposable Ren'Py project, isolated home and a matching real save"]
    fn real_game_exit_refresh() {
        let tmp = tempfile::tempdir().unwrap();
        let project = std::env::var_os("VNCOVE_TEST_PROJECT").unwrap();
        let save = std::env::var_os("VNCOVE_TEST_SAVE").unwrap();
        // Mirror only the project content. Never write a slot into the source installation.
        let source = Path::new(&project).join("game");
        let target = tmp.path().join("game");
        for entry in walkdir::WalkDir::new(&source)
            .into_iter()
            .filter_entry(|e| e.file_name() != "saves" && e.file_name() != "cache")
        {
            let entry = entry.unwrap();
            let dest = target.join(entry.path().strip_prefix(&source).unwrap());
            if entry.file_type().is_dir() {
                std::fs::create_dir_all(dest).unwrap();
            } else if entry.file_type().is_file() {
                std::fs::copy(entry.path(), dest).unwrap();
            }
        }
        let (conn, game) = setup(tmp.path(), tmp.path());
        let before = scan(&game, tmp.path()).unwrap();
        assert!(!before.is_empty());
        db::save_game_characters(&conn, &game.id, &before).unwrap();
        let saves = target.join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::copy(save, saves.join("auto-1-LT1.save")).unwrap();
        let fresh = scan(&game, tmp.path()).unwrap();
        assert!(apply(&conn, &game, &before, &fresh).unwrap());
        let after = db::list_game_characters(&conn, &game.id).unwrap();
        assert_eq!(before.len(), after.len());
        let current = after
            .iter()
            .find(|c| {
                c.notes
                    .as_deref()
                    .unwrap_or("")
                    .contains("Appearance: Latest save")
            })
            .unwrap();
        let old = before.iter().find(|c| c.id == current.id).unwrap();
        println!(
            "{}: {:?} -> {:?}",
            current.name, old.image_url, current.image_url
        );
        assert_ne!(old.image_url, current.image_url);
        assert!(!apply(&conn, &game, &after, &fresh).unwrap());
    }
}
