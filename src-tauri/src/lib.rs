#![cfg_attr(test, allow(clippy::disallowed_methods, reason = "tests make their own files"))]
#![cfg_attr(not(target_os = "macos"), allow(clippy::needless_return))]
use rusqlite::Connection;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{State, Manager, AppHandle, Emitter};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use uuid::Uuid;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::sync::Mutex as StdMutex;
use std::collections::HashMap as StdHashMap;
use std::time::{Duration, Instant};
use launch_wait::Opened;

/// Titles being opened (`None`), or opened a moment ago. Keeps a double click from opening two.
static OPENING: StdMutex<Option<StdHashMap<String, Option<Instant>>>> = StdMutex::new(None);
const LAUNCH_COOLDOWN_SECS: u64 = 5;

/// One attempt to open a title. Unless it `opened`, the next attempt may follow at once.
struct Opening {
    id: String,
    since: Instant,
    opened: bool,
}

impl Opening {
    /// `None` while the title is already being opened.
    fn begin(id: &str) -> Option<Self> {
        let mut guard = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(StdHashMap::new);
        match map.get(id) {
            Some(None) => return None,
            Some(Some(at)) if at.elapsed() < Duration::from_secs(LAUNCH_COOLDOWN_SECS) => return None,
            _ => {}
        }
        map.insert(id.into(), None);
        Some(Self { id: id.into(), since: Instant::now(), opened: false })
    }
}

impl Drop for Opening {
    fn drop(&mut self) {
        let mut guard = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        let map = guard.get_or_insert_with(StdHashMap::new);
        if self.opened {
            map.insert(std::mem::take(&mut self.id), Some(self.since));
        } else {
            map.remove(&self.id);
        }
    }
}

/// Active play sessions for play_time_secs accumulation.
static PLAY_SESSIONS: StdMutex<Option<StdHashMap<String, Instant>>> = StdMutex::new(None);
const MAX_SESSION_SECS: u64 = 8 * 3600;
/// Journal row of each running session (game id → row id, seconds logged so far), so
/// periodic checkpoints extend one entry instead of logging a new one every time.
static OPEN_SESSION_ROWS: StdMutex<Option<StdHashMap<String, (String, i64)>>> = StdMutex::new(None);


pub mod db;
pub mod scanner;
mod installs;
pub mod vndb;
pub mod engine;
pub mod cores;
pub mod services;
pub mod saves;
pub mod sandbox;
pub mod containment;
pub mod launch_plan;
mod launch_wait;
pub mod private_copy;
mod title_lock;
mod tool;
mod pickers;
pub mod art;
pub mod music;
pub mod cast;
mod portrait_refresh;
pub mod updates;
pub mod renpy_sdk;
pub mod game_files;
pub mod security;
mod downloads;
mod imports;
mod steps;
mod telemetry;
#[cfg(test)]
mod link_tests;
mod net;

use db::{Game, UpdateGame};
use engine::Engine;
use game_files::{chosen, GameFiles};

pub struct AppState {
    pub db: Mutex<Option<Connection>>,
}

fn with_db<F, T>(state: &AppState, f: F) -> Result<T, String>
where
    F: FnOnce(&Connection) -> Result<T, String>,
{
    let db = state.db.lock().map_err(|e| e.to_string())?;
    let conn = db.as_ref().ok_or("Database not initialized")?;
    f(conn)
}

/// Every title's name, which Spark folder matching needs so one title never takes another's folder.
#[cfg(target_os = "macos")]
fn library_titles(state: &State<AppState>) -> Result<Vec<String>, String> {
    let games = with_db(state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))?;
    Ok(games.into_iter().map(|game| game.title).collect())
}

/// `library_titles`, unless another title would sync `game`'s folder too.
#[cfg(target_os = "macos")]
fn with_own_sync_folder(state: &State<AppState>, game: &Game) -> Result<Vec<String>, String> {
    let games = with_db(state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))?;
    saves::spark_sync::check_own_folder(game, &games)?;
    Ok(games.into_iter().map(|game| game.title).collect())
}

fn engine_from_str(s: &str) -> Engine {
    Engine::from_str(s).unwrap_or(Engine::Other)
}

fn end_play_session(state: &State<AppState>, game_id: &str) -> Result<(), String> {
    let secs = {
        let mut guard = PLAY_SESSIONS.lock().map_err(|e| e.to_string())?;
        let map = guard.get_or_insert_with(StdHashMap::new);
        match map.remove(game_id) {
            Some(start) => Instant::now()
                .duration_since(start)
                .as_secs()
                .min(MAX_SESSION_SECS),
            None => 0,
        }
    };
    let result = if secs == 0 {
        Ok(())
    } else {
        apply_play_session_deltas(state, vec![(game_id.to_string(), secs)])
    };
    // The session is over: the next launch starts a fresh journal entry.
    if let Ok(mut guard) = OPEN_SESSION_ROWS.lock() {
        if let Some(map) = guard.as_mut() {
            map.remove(game_id);
        }
    }
    result
}

/// Bank the time played since the last checkpoint without ending the session, so a
/// crash or force-quit loses at most one heartbeat interval.
fn checkpoint_play_session(state: &State<AppState>, game_id: &str) -> Result<(), String> {
    let secs = {
        let mut guard = PLAY_SESSIONS.lock().map_err(|e| e.to_string())?;
        let map = guard.get_or_insert_with(StdHashMap::new);
        match map.get_mut(game_id) {
            Some(start) => {
                let now = Instant::now();
                let secs = now.duration_since(*start).as_secs();
                if secs > 0 {
                    *start = now;
                }
                secs.min(MAX_SESSION_SECS)
            }
            // Not running (already ended): nothing to bank.
            None => 0,
        }
    };
    if secs == 0 {
        return Ok(());
    }
    apply_play_session_deltas(state, vec![(game_id.to_string(), secs)])
}

fn apply_play_session_deltas(
    state: &State<AppState>,
    pending: Vec<(String, u64)>,
) -> Result<(), String> {
    for (id, secs) in pending {
        let _ = with_db(state, |conn| {
            if let Ok(Some(mut g)) = db::get_game(conn, &id) {
                g.play_time_secs = g.play_time_secs.saturating_add(secs as i64);
                let now = chrono::Utc::now().to_rfc3339();
                g.last_played = Some(now.clone());
                db::update_game(conn, &g).map_err(|e| e.to_string())?;

                // Automatically record session log: extend this session's row if a
                // checkpoint already created one, otherwise start it.
                let mut rows = OPEN_SESSION_ROWS.lock().map_err(|e| e.to_string())?;
                let rows = rows.get_or_insert_with(StdHashMap::new);
                let extended = match rows.get(&id) {
                    Some((row_id, logged)) => {
                        let total = logged + secs as i64;
                        // 0 rows = the reader deleted the entry mid-session; start a new one.
                        if db::extend_reading_session(conn, row_id, &now, total).unwrap_or(0) > 0 {
                            Some((row_id.clone(), total))
                        } else {
                            None
                        }
                    }
                    None => None,
                };
                let entry = match extended {
                    Some(e) => e,
                    None => {
                        let started_at = chrono::Utc::now()
                            .checked_sub_signed(chrono::Duration::seconds(secs as i64))
                            .map(|d| d.to_rfc3339())
                            .unwrap_or_else(|| now.clone());
                        let session = db::ReadingSession {
                            id: uuid::Uuid::new_v4().to_string(),
                            game_id: id.clone(),
                            started_at,
                            ended_at: now,
                            duration_secs: secs as i64,
                            notes: None,
                        };
                        let _ = db::log_reading_session(conn, &session);
                        (session.id, secs as i64)
                    }
                };
                rows.insert(id.clone(), entry);
            }
            Ok(())
        });
    }
    Ok(())
}

fn start_play_session(game_id: &str) {
    if let Ok(mut guard) = PLAY_SESSIONS.lock() {
        let map = guard.get_or_insert_with(StdHashMap::new);
        // Preserve earliest start if already running.
        map.entry(game_id.to_string()).or_insert_with(Instant::now);
    }
}

fn app_data(app: &AppHandle) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|e| e.to_string())
}

/// Keep an explicit user/VNDB title when provided; otherwise prefer
/// script/plist/metadata discovery over humanized zip/folder stems.
fn prefer_discovered_title(
    path: &Path,
    engine: &Engine,
    discovered: String,
    title_override: Option<String>,
) -> String {
    if let Some(ovr) = title_override.filter(|t| !t.trim().is_empty()) {
        return ovr.trim().to_string();
    }
    if let Some(meta) = scanner::title_extract::discover_metadata_title(path, engine) {
        return meta;
    }
    if discovered.trim().is_empty() {
        "Imported Game".into()
    } else {
        discovered
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameFeatureOptions {
    #[serde(default = "default_true")]
    pub sandboxed: bool,
    #[serde(default)]
    pub managed_install: bool,
    #[serde(default = "default_true")]
    pub block_network: bool,
    /// Pinned host runtime / SDK path. DB column remains `renpy_sdk`.
    #[serde(default, alias = "renpy_sdk")]
    pub pinned_runtime: Option<String>,
    #[serde(default)]
    pub override_annoyances: bool,
    #[serde(default)]
    pub a11y_tts: bool,
    #[serde(default)]
    pub a11y_fonts: bool,
    #[serde(default)]
    pub a11y_translate: bool,
    #[serde(default)]
    pub auto_extract_art: bool,
    #[serde(default)]
    pub tweaks: Option<String>,
}

/// A title nobody made a choice about is sandboxed and offline.
impl Default for GameFeatureOptions {
    fn default() -> Self {
        serde_json::from_value(serde_json::json!({})).expect("every option has a default")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourcePreview {
    pub source_path: String,
    pub is_zip: bool,
    pub engine: String,
    pub title: String,
    pub version: Option<String>,
    pub query_titles: Vec<String>,
    pub developer: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CommitImportRequest {
    pub source_path: String,
    pub title: String,
    pub engine: Option<String>,
    pub version: Option<String>,
    pub developer: Option<String>,
    pub dev_status: Option<String>,
    pub notes: Option<String>,
    pub vndb_id: Option<String>,
    pub itch_url: Option<String>,
    pub patreon_url: Option<String>,
    pub options: GameFeatureOptions,
    /// The reader was shown the titles it could be and said that it is none of them.
    #[serde(default)]
    pub is_another_game: bool,
}

#[derive(Debug, Deserialize)]
pub struct UpdateInstallRequest {
    pub game_id: String,
    pub source_path: String,
    pub title: Option<String>,
    pub version: Option<String>,
    pub developer: Option<String>,
    pub dev_status: Option<String>,
    pub vndb_id: Option<String>,
    pub itch_url: Option<String>,
    pub patreon_url: Option<String>,
    pub options: Option<GameFeatureOptions>,
    pub keep_old_version: Option<bool>,
    pub keep_old_versions: Option<String>,
}

fn apply_options(game: &mut Game, opts: &GameFeatureOptions) {
    game.sandboxed = opts.sandboxed;
    game.managed_install = opts.managed_install;
    game.block_network = opts.block_network;
    game.pinned_runtime = opts.pinned_runtime.clone().filter(|s| !s.trim().is_empty());
    game.override_annoyances = opts.override_annoyances;
    game.a11y_tts = opts.a11y_tts;
    game.a11y_fonts = opts.a11y_fonts;
    game.a11y_translate = opts.a11y_translate;
    game.auto_extract_art = opts.auto_extract_art;
    if opts.tweaks.is_some() {
        game.tweaks = opts.tweaks.clone();
    }
}

fn new_game_from_import(
    path: &Path,
    title_override: Option<String>,
    engine_override: Option<Engine>,
    opts: &GameFeatureOptions,
) -> Result<Game, String> {
    if !chosen::exists(path) {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    let engine = engine_override.unwrap_or_else(|| scanner::detect_engine(path));
    let (discovered, _) = scanner::title_extract::discover_title(path, &engine);
    let title = prefer_discovered_title(path, &engine, discovered, title_override);
    let version = scanner::title_extract::discover_version(path, &engine);
    let mut game = Game {
        id: Uuid::new_v4().to_string(),
        title,
        path: path.to_string_lossy().to_string(),
        engine: engine.as_str().to_string(),
        cover_image: None,
        vndb_id: None,
        status: "unread".into(),
        // A guess would show as fact. A VNDB match or the reader sets it.
        dev_status: "unknown".into(),
        rating: None,
        notes: None,
        date_added: Utc::now().to_rfc3339(),
        last_played: None,
        play_time_secs: 0,
        version,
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
        block_network: true,
        renpy_sdk: None,
        pinned_runtime: None,
        last_sdk: None,
        override_annoyances: false,
        a11y_tts: false,
        a11y_fonts: false,
        a11y_translate: false,
        auto_extract_art: false,
        auto_extract_music: false,
        last_update_check_at: None,
        tweaks: None,
        keep_old_versions: Some("ask".into()),
        route_tracking_mode: None,
        length_override_minutes: None,
        script_length_minutes: None,
        script_word_count: None,
        progress_offset_minutes: None,
        route_spoiler_policy: None,
        tags: vec![],
    };
    apply_options(&mut game, opts);
    Ok(game)
}

/// What must hold before anything is set up or started, in this order: the title's folder is there,
/// and the reader has said yes to it when VNCove asks about new titles (`ask`).
async fn check_can_start(game: &Game, app_data: &Path, ask: bool, approval: Option<String>) -> Result<(), String> {
    // Said here, before a later step fails on the missing path with less to go on.
    if !chosen::exists(Path::new(&game.path)) {
        return Err("GAME_MISSING".into());
    }
    // A title copied from Spark, or one whose download failed, has only its saves.
    if game.missing_build && !saves::spark_sync::is_game_installed(Path::new(&game.path)) {
        return Err("NO_GAME_FILES".into());
    }
    if ask {
        let (title, tweaks) = (security::approval::Title::new(game, app_data), game.tweaks.clone());
        let path = PathBuf::from(&game.path);
        let approved = tokio::task::spawn_blocking(move || {
            title.may_open(approval.as_deref(), || cores::renpy::launch::apply_tweaks(&path, tweaks.as_deref()))
        });
        if !approved.await.map_err(|e| e.to_string())?? {
            return Err(security::approval::NEEDS_APPROVAL.into());
        }
    }
    Ok(())
}

/// What the title's history says about an update. `kept` is the previous version's folder, if VNCove
/// didn't delete it. It may have been gone before the update.
fn install_note(kept: Option<&Path>) -> String {
    match kept.filter(|folder| chosen::exists(folder)) {
        Some(folder) => format!(
            "Install updated via VNCove (previous version kept at {})",
            folder.file_name().and_then(|n| n.to_str()).unwrap_or("library")
        ),
        None => "Install updated via VNCove".to_string(),
    }
}

/// List the files of an install that VNCove made. Without the list, an update keeps the old version.
fn note_install(app: &AppHandle, game: &Game) {
    if game.managed_install {
        let _ = app_data(app).and_then(|ad| installs::note_files(&ad, game));
    }
}

fn finalize_sandbox(app: &AppHandle, game: &Game) -> Result<(), String> {
    if !game.sandboxed {
        return Ok(());
    }
    let app_data = app_data(app)?;
    sandbox::ensure_sandbox_dirs(&app_data, &game.id)?;
    Ok(())
}

fn apply_vndb_detail(game: &mut Game, detail: vndb::VndbDetail) {
    game.vndb_id = Some(detail.id);
    if let Some(desc) = detail.description {
        game.vndb_description = Some(desc);
    }
    if let Some(rating) = detail.rating {
        game.vndb_rating = Some(rating);
    }
    if !detail.title.is_empty() {
        game.title = detail.title;
    }
    // VNDB doesn't know the status of every title.
    if detail.dev_status != "unknown" {
        game.dev_status = detail.dev_status;
    }
    game.developer = detail.developer;
    game.publishers = detail.publishers;
    game.vndb_length = detail.length_label;
    if !detail.relations.is_empty() {
        let lines: Vec<String> = detail
            .relations
            .iter()
            .map(|r| format!("{} — {}", r.relation, r.title))
            .collect();
        game.vndb_relations = Some(lines.join("\n"));
    } else {
        game.vndb_relations = None;
    }
    if !detail.tags.is_empty() {
        game.tags = detail.tags;
    }
    // An address that the reader entered stays.
    for (known, found) in [(&mut game.itch_url, detail.itch_url), (&mut game.patreon_url, detail.patreon_url)] {
        if known.as_deref().is_none_or(|known| known.trim().is_empty()) {
            *known = found;
        }
    }
}

/// How long linking waits for the cover. After that it arrives by itself.
const COVER_PATIENCE: Duration = Duration::from_secs(2);

/// Use the cover of the VNDB entry that `linked` was just linked to, unless the title is gone, has
/// another cover or was linked to something else since.
fn set_arrived_cover(
    conn: &rusqlite::Connection,
    app_data: &Path,
    linked: &Game,
    cover: &vndb::Cover,
) -> Result<Option<Game>, String> {
    let now = db::get_game(conn, &linked.id).map_err(|e| e.to_string())?;
    let unchanged = |now: &Game| now.vndb_id == linked.vndb_id && now.cover_image == linked.cover_image;
    let Some(mut game) = now.filter(unchanged) else { return Ok(None) };
    let vndb_id = game.vndb_id.as_deref().ok_or("The title isn’t linked to VNDB.")?;
    game.cover_image = Some(cover.save(app_data, &game.id, vndb_id)?);
    db::update_game(conn, &game).map_err(|e| e.to_string())?;
    Ok(Some(game))
}

async fn link_vndb_internal(
    game_id: &str,
    vndb_id: &str,
    app: &AppHandle,
    state: &State<'_, AppState>,
) -> Result<Game, String> {
    let detail = vndb::get_vn(vndb_id).await?;

    let cover_url = detail.cover_image_url.clone();
    let linked = with_db(state, |conn| {
        let mut game = db::get_game(conn, game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))?;

        apply_vndb_detail(&mut game, detail);

        db::update_game(conn, &game).map_err(|e| e.to_string())?;
        db::get_game(conn, game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Failed to read back game after VNDB link".into())
    })?;
    let Some(url) = cover_url else { return Ok(linked) };

    let (app_for_cover, ad, title) = (app.clone(), app_data(app)?, linked.clone());
    let arrives = tokio::spawn(async move {
        let cover = vndb::download_cover(&url).await.ok()?;
        let state = app_for_cover.state::<AppState>();
        let game = with_db(&state, |conn| set_arrived_cover(conn, &ad, &title, &cover)).ok()??;
        let _ = app_for_cover.emit("vncove-cover-arrived", &game);
        Some(game)
    });
    // Running out of patience doesn't stop the download.
    let arrived = tokio::time::timeout(COVER_PATIENCE, arrives).await;
    Ok(arrived.ok().and_then(Result::ok).flatten().unwrap_or(linked))
}

/// Add an import to the library and set it up. A copy that VNCove made for it goes if that fails.
async fn add_import(app: &AppHandle, state: &State<'_, AppState>, import: imports::Import) -> Result<Game, String> {
    let ad = app_data(app)?;
    let game = import.game.clone();
    let added = match imports::add(state, &ad, import).await {
        Ok(added) => added,
        Err(e) => {
            imports::discard_copy(&game, resolve_library_path(app, state, None).ok(), &ad);
            return Err(e);
        }
    };
    let game = added.game;
    note_install(app, &game);
    // It is in the library now, and opening it makes these folders too.
    let _ = finalize_sandbox(app, &game);
    if let Some(note) = added.note {
        let _ = app.emit("vncove-import-note", note);
    }
    if let Some(warning) = added.warning {
        let _ = app.emit("vncove-import-warning", warning);
    }
    Ok(game)
}

/// Whether a title is only the name of the title’s folder and looks like one. Any other one was typed, or came from the
/// game or VNDB, and stays.
fn is_folder_title(title: &str, path: &Path) -> bool {
    use scanner::title_extract::normalize_key;
    let folder = path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
    let key = normalize_key(title);
    let tidy = title.contains(' ') && !title.contains(|c: char| c == '-' || c.is_ascii_digit());
    !tidy && (key == normalize_key(&folder) || key == normalize_key(&scanner::humanize_title(&folder)))
}

async fn run_suggest_vndb_match(
    game_id: &str,
    auto_link: bool,
    app: &AppHandle,
    state: &State<'_, AppState>,
) -> Result<vndb::VndbSuggestion, String> {
    let game = with_db(state, |conn| {
        db::get_game(conn, game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Game not found".into())
    })?;

    let path = PathBuf::from(&game.path);
    let engine = engine_from_str(&game.engine);
    let mut queries = if chosen::exists(&path) {
        scanner::title_extract::discover_title(&path, &engine).1
    } else {
        Vec::new()
    };
    // With no title in the files there is nothing better than the one it has.
    let extracted = queries.first().unwrap_or(&game.title).clone();

    if !queries.iter().any(|q| q.eq_ignore_ascii_case(&game.title)) {
        queries.insert(0, game.title.clone());
    }
    if !queries.iter().any(|q| q.eq_ignore_ascii_case(&extracted)) {
        queries.insert(0, extracted.clone());
    }

    if extracted != game.title && is_folder_title(&game.title, &path) {
        let _ = with_db(state, |conn| {
            let mut g = game.clone();
            g.title = extracted.clone();
            db::update_game(conn, &g).map_err(|e: rusqlite::Error| e.to_string())?;
            Ok(())
        });
    }

    let candidates = tokio::time::timeout(
        std::time::Duration::from_secs(14),
        vndb::suggest_matches(&queries),
    )
    .await
    .map_err(|_| vndb::UNREACHABLE.to_string())??;
    let mut auto_linked_id = None;

    if auto_link {
        if let Some(best) = vndb::should_auto_link(&candidates) {
            let vndb_id = best.id.clone();
            if let Ok(Ok(_)) = tokio::time::timeout(
                std::time::Duration::from_secs(20),
                link_vndb_internal(game_id, &vndb_id, app, state),
            )
            .await { auto_linked_id = Some(vndb_id) }
        }
    }

    Ok(vndb::VndbSuggestion {
        extracted_title: extracted,
        query_titles: queries,
        candidates,
        auto_linked_id,
    })
}

fn resolve_library_path(app: &AppHandle, state: &State<'_, AppState>, library_path: Option<String>) -> Result<PathBuf, String> {
    match library_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Ok(PathBuf::from(p)),
        None => {
            let stored = with_db(state, |conn| {
                db::get_setting(conn, "library_path").map_err(|e| e.to_string())
            })?;
            match stored.filter(|s| !s.trim().is_empty()) {
                Some(p) => Ok(PathBuf::from(p)),
                None => {
                    let default_lib = app_data(app)?.join("library");
                    chosen::create_dir_all(&default_lib).map_err(|e| e.to_string())?;
                    let s = default_lib.to_string_lossy().to_string();
                    with_db(state, |conn| {
                        db::set_setting(conn, "library_path", &s).map_err(|e| e.to_string())
                    })?;
                    Ok(default_lib)
                }
            }
        }
    }
}

fn analyze_path(path: &Path) -> Result<SourcePreview, String> {
    if !chosen::exists(path) {
        return Err(format!("Path does not exist: {}", path.display()));
    }
    let is_zip = chosen::is_file(path)
        && path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("zip"))
            .unwrap_or(false);

    if is_zip {
        let file = chosen::open(path).map_err(|e| e.to_string())?;
        let mut archive = zip::ZipArchive::new(file)
            .map_err(|_| scanner::DAMAGED_ZIP.to_string())?;
        if archive.is_empty() { return Err("This ZIP is empty. Choose a game archive.".into()); }
        if scanner::is_locked_zip(&mut archive) { return Err(scanner::LOCKED_ZIP.into()); }
        // Lightweight preview without full extract: inspect zip entries for scripts, plists, and metadata
        let (title, query_titles, version) = scanner::title_extract::discover_title_and_version_zip(path);
        let engine = crate::cores::detect_engine_zip(path);
        return Ok(SourcePreview {
            source_path: path.to_string_lossy().into_owned(),
            is_zip: true,
            engine: engine.as_str().to_string(),
            title,
            version,
            query_titles,
            developer: None,
        });
    }

    let dir_path = if chosen::is_dir(path) {
        path.to_path_buf()
    } else {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase());
        match ext.as_deref() {
            Some("rar") | Some("7z") => {
                return Err("Only zip archives are supported. Unzip first, then choose the folder.".into());
            }
            Some("exe") | Some("sh") | Some("x86_64") | Some("appimage") => path
                .parent()
                .filter(|p| chosen::is_dir(p))
                .map(|p| p.to_path_buf())
                .ok_or_else(|| "Choose a folder or zip file".to_string())?,
            _ => return Err("Choose a folder or zip file".into()),
        }
    };
    let engine = scanner::detect_engine(&dir_path);
    let (title, queries) = scanner::title_extract::discover_title(&dir_path, &engine);
    let version = scanner::title_extract::discover_version(&dir_path, &engine);
    Ok(SourcePreview {
        source_path: dir_path.to_string_lossy().into_owned(),
        is_zip: false,
        engine: engine.as_str().to_string(),
        title,
        version,
        query_titles: queries,
        developer: None,
    })
}

// ——— Asset protocol scope ———

/// What the web view may load through `asset://` for one title: its install folder,
/// recursively, and a cover file kept outside that folder. App data (caches, extracted
/// art and music, save thumbnails, VNDB covers) is allowed statically in `tauri.conf.json`.
fn game_asset_grants(game_path: &str, cover_image: Option<&str>) -> Vec<(PathBuf, bool)> {
    let mut grants = Vec::new();
    let root = Path::new(game_path);
    // Never grant a filesystem root, even if a title was imported from one.
    if root.is_absolute() && root.parent().is_some() {
        if chosen::is_file(root) {
            if let Some(parent) = root.parent().filter(|p| p.parent().is_some()) {
                grants.push((parent.to_path_buf(), true));
            }
        } else {
            grants.push((root.to_path_buf(), true));
        }
    }
    if let Some(cover) = cover_image {
        let cover = Path::new(cover);
        if cover.is_absolute() && !grants.iter().any(|(dir, _)| cover.starts_with(dir)) {
            grants.push((cover.to_path_buf(), false));
        }
    }
    grants
}

/// Let the web view show these titles' covers, art, music and portraits.
fn allow_game_assets(app: &AppHandle, games: &[Game]) {
    let scope = app.asset_protocol_scope();
    for game in games {
        for (path, recursive) in game_asset_grants(&game.path, game.cover_image.as_deref()) {
            let _ = if recursive {
                scope.allow_directory(&path, true)
            } else {
                scope.allow_file(&path)
            };
        }
    }
}

// ——— Tauri commands ———

const ASK_UNVERIFIED_SETTING: &str = "ask_unverified";

/// Whether VNCove asks before opening new or changed files (on unless turned off).
#[tauri::command]
fn get_ask_unverified(state: State<'_, AppState>) -> Result<bool, String> {
    with_db(&state, |conn| {
        let value = db::get_setting(conn, ASK_UNVERIFIED_SETTING).map_err(|e| e.to_string())?;
        Ok(value.as_deref() != Some("0"))
    })
}

#[tauri::command]
fn set_ask_unverified(enabled: bool, state: State<'_, AppState>) -> Result<(), String> {
    with_db(&state, |conn| {
        db::set_setting(conn, ASK_UNVERIFIED_SETTING, if enabled { "1" } else { "0" })
            .map_err(|e| e.to_string())
    })
}

/// Details for the prompt shown when `launch_game` returns `NEEDS_APPROVAL`.
#[tauri::command]
async fn get_launch_approval(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<security::approval::LaunchApproval, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let title = security::approval::Title::new(&game, &app_data(&app)?);
    tokio::task::spawn_blocking(move || title.describe()).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn suggest_vndb_match(
    game_id: String,
    auto_link: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<vndb::VndbSuggestion, String> {
    run_suggest_vndb_match(&game_id, auto_link.unwrap_or(false), &app, &state).await
}

#[tauri::command]
async fn search_vndb(query: String) -> Result<Vec<vndb::VndbResult>, String> {
    vndb::search_vn(&query).await
}

#[tauri::command]
async fn link_vndb(
    game_id: String,
    vndb_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    link_vndb_internal(&game_id, &vndb_id, &app, &state).await
}

/// Analyze a path before import (wizard step 1→2).
#[tauri::command]
fn analyze_source(path: String) -> Result<SourcePreview, String> {
    let p = PathBuf::from(path.trim());
    if p.components().count() == 1 {
        return Err("Couldn’t open that file. Try Choose instead.".into());
    }
    analyze_path(&p)
}

/// VNDB candidates from extracted titles (wizard — no game row yet).
#[tauri::command]
async fn suggest_vndb_for_queries(
    queries: Vec<String>,
) -> Result<vndb::VndbSuggestion, String> {
    let qs: Vec<String> = queries
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if qs.is_empty() {
        return Ok(vndb::VndbSuggestion {
            extracted_title: String::new(),
            query_titles: vec![],
            candidates: vec![],
            auto_linked_id: None,
        });
    }
    let extracted = qs[0].clone();
    let candidates = tokio::time::timeout(
        std::time::Duration::from_secs(14),
        vndb::suggest_matches(&qs),
    )
    .await
    .map_err(|_| vndb::UNREACHABLE.to_string())??;
    let auto_linked_id = vndb::should_auto_link(&candidates).map(|c| c.id.clone());
    Ok(vndb::VndbSuggestion {
        extracted_title: extracted,
        query_titles: qs,
        candidates,
        auto_linked_id,
    })
}

fn notify_bundle_warning(app: &AppHandle, root: &Path) {
    if let Some(message) = scanner::bundle_import_warning(root) {
        let _ = app.emit("vncove-import-warning", message);
    }
}

/// Refuse a folder that is already in the library, before anything is copied from it.
async fn check_source_is_new(state: &AppState, source: &Path) -> Result<(), String> {
    let library = with_db(state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))?;
    let source = source.to_path_buf();
    let check = move || imports::check_new_folder(&scanner::resolve_game_root(&source), &library);
    tokio::task::spawn_blocking(check).await.map_err(|e| e.to_string())?
}

/// Wizard finish: install + apply metadata + options.
async fn commit_import(
    request: CommitImportRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    let source = PathBuf::from(request.source_path.trim());
    if !chosen::exists(&source) {
        return Err(format!("Source not found: {}", source.display()));
    }
    let is_zip = imports::is_zip(&source);
    if !is_zip {
        check_source_is_new(&state, &source).await?;
    }

    let opts = request.options;
    let chosen_source = source.clone();
    let game_root = if is_zip {
        let lib = resolve_library_path(&app, &state, None)?;
        let _ = app.emit(
            "import-progress",
            scanner::ImportProgress {
                stage: "extracting".into(),
                current: 0,
                total: 0,
                message: "Unpacking…".into(),
            },
        );
        let app_for_progress = app.clone();
        let zip_for_task = source.clone();
        let lib_for_task = lib.clone();
        let imported = tauri::async_runtime::spawn_blocking(move || {
            scanner::import_zip(&zip_for_task, &lib_for_task, |progress| {
                let _ = app_for_progress.emit("import-progress", progress);
            })
        })
        .await
        .map_err(|e| format!("Import task failed: {e}"))??;
        imported.game_root
    } else if opts.managed_install {
        let lib = resolve_library_path(&app, &state, None)?;
        tauri::async_runtime::spawn_blocking(move || installs::copy_folder(&source, &lib))
            .await.map_err(|e| format!("Copy task failed: {e}"))??
    } else {
        // Folders may wrap the real install one level down (e.g. disc junk).
        scanner::resolve_game_root(&source)
    };

    // Prefer filesystem detect on the resolved install tree. Preview may have
    // been "other" for zips (or weak); never lock that in after extract.
    let detected = scanner::detect_engine(&game_root);
    let engine = if detected != Engine::Other {
        detected
    } else {
        match request.engine.as_deref().map(engine_from_str) {
            Some(e) if e != Engine::Other => e,
            _ => detected,
        }
    };
    let title_override = (!request.title.trim().is_empty())
        .then(|| request.title.trim().to_string());

    let mut game = new_game_from_import(
        &game_root,
        title_override,
        Some(engine.clone()),
        &opts,
    )?;
    if is_zip || opts.managed_install {
        game.managed_install = true;
    }
    if let Some(v) = request.version.filter(|s| !s.trim().is_empty()) {
        game.version = Some(v);
    } else if game.version.is_none() {
        game.version = scanner::title_extract::discover_version(
            &game_root,
            &engine,
        );
    }
    if let Some(d) = request.developer.filter(|s| !s.trim().is_empty()) {
        game.developer = Some(d);
    }
    if let Some(ds) = request.dev_status.filter(|s| !s.trim().is_empty()) {
        game.dev_status = ds;
    }
    if let Some(n) = request.notes {
        game.notes = Some(n);
    }
    if let Some(u) = request.itch_url {
        game.itch_url = Some(u);
    }
    if let Some(u) = request.patreon_url {
        game.patreon_url = Some(u);
    }

    let join = if request.is_another_game { imports::Join::Never } else { imports::Join::IfCertain };
    let import = imports::Import::new(game, &chosen_source, request.vndb_id.clone(), join);
    let mut game = add_import(&app, &state, import).await?;
    if let Some(ref vndb_id) = request.vndb_id {
        if !vndb_id.trim().is_empty() {
            if let Ok(linked) = link_vndb_internal(&game.id, vndb_id.trim(), &app, &state).await {
                game = linked;
            }
        }
    }

    if game.auto_extract_art {
        let ad = app_data(&app)?;
        maybe_auto_extract_art(&game, &ad);
    }
    if game.auto_extract_music {
        let ad = app_data(&app)?;
        maybe_auto_extract_music(&game, &ad);
    }

    let _ = app.emit(
        "import-progress",
        scanner::ImportProgress {
            stage: "done".into(),
            current: 1,
            total: 1,
            message: "Done".into(),
        },
    );

    notify_bundle_warning(&app, &game_root);
    Ok(game)
}

/// Active batch scan cancellation tokens keyed by scan_id.
static BATCH_SCAN_CANCELS: StdMutex<Option<StdHashMap<String, Arc<AtomicBool>>>> =
    StdMutex::new(None);
/// Active batch import cancellation token.
static BATCH_IMPORT_CANCEL: StdMutex<Option<Arc<AtomicBool>>> = StdMutex::new(None);
/// Active background VNDB enrichment cancellation token.
static VNDB_ENRICH_CANCEL: StdMutex<Option<Arc<AtomicBool>>> = StdMutex::new(None);

#[derive(Debug, Clone, Deserialize)]
pub struct BatchImportItem {
    pub source_path: String,
    pub title: String,
    pub engine: String,
    pub version: Option<String>,
    pub is_zip: bool,
    /// The title with only saves that this is the game for, if the reader agreed to that.
    #[serde(default)]
    pub join_game_id: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BatchImportRequest {
    pub items: Vec<BatchImportItem>,
    #[serde(default)]
    pub copy_folders: bool,
    #[serde(default = "default_true")]
    pub sandboxed: bool,
    pub collection_id: Option<String>,
    #[serde(default = "default_true")]
    pub auto_match_vndb: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchImportProgress {
    pub completed: usize,
    pub total: usize,
    pub current_title: String,
    pub stage: String,
    pub succeeded: usize,
    pub failed: usize,
    pub item_current: u64,
    pub item_total: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchImportFailure {
    pub source_path: String,
    pub title: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchImportSummary {
    pub imported_games: Vec<Game>,
    pub failures: Vec<BatchImportFailure>,
    pub cancelled: bool,
    pub vndb_enrichment_started: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VndbEnrichmentProgress {
    pub done: usize,
    pub total: usize,
    pub linked: usize,
    pub skipped: usize,
    pub current_title: String,
    pub active: bool,
}

#[tauri::command]
fn check_folder_is_batch(path: String) -> bool {
    let p = PathBuf::from(path.trim());
    scanner::batch::is_multi_game_folder(&p)
}

#[tauri::command]
async fn scan_batch_sources(
    paths: Vec<String>,
    scan_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<scanner::batch::BatchScanSummary, String> {
    let roots: Vec<PathBuf> = paths
        .into_iter()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    if roots.is_empty() {
        return Err("No folders or files provided to scan.".into());
    }

    let existing_games =
        with_db(&state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))?;

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut guard = BATCH_SCAN_CANCELS.lock().map_err(|e| e.to_string())?;
        let map = guard.get_or_insert_with(StdHashMap::new);
        map.insert(scan_id.clone(), cancel.clone());
    }

    let scan_id_task = scan_id.clone();
    let app_task = app.clone();
    let cancel_task = cancel.clone();

    let summary = tauri::async_runtime::spawn_blocking(move || {
        scanner::batch::discover_batch_sources(
            &roots,
            &existing_games,
            &scan_id_task,
            &cancel_task,
            |cand| {
                let _ = app_task.emit("batch-scan-item", cand);
            },
            |prog| {
                let _ = app_task.emit("batch-scan-progress", prog);
            },
        )
    })
    .await
    .map_err(|e| format!("Batch scan task failed: {e}"))?;

    if let Ok(mut guard) = BATCH_SCAN_CANCELS.lock() {
        if let Some(map) = guard.as_mut() {
            map.remove(&scan_id);
        }
    }

    Ok(summary)
}

#[tauri::command]
fn cancel_batch_scan(scan_id: String) -> Result<(), String> {
    let guard = BATCH_SCAN_CANCELS.lock().map_err(|e| e.to_string())?;
    if let Some(map) = guard.as_ref() {
        if let Some(flag) = map.get(&scan_id) {
            flag.store(true, Ordering::Relaxed);
        }
    }
    Ok(())
}

#[tauri::command]
fn cancel_batch_import() -> Result<(), String> {
    let guard = BATCH_IMPORT_CANCEL.lock().map_err(|e| e.to_string())?;
    if let Some(flag) = guard.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

fn spawn_vndb_enrichment(app: AppHandle, game_ids: Vec<String>) {
    if game_ids.is_empty() {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    if let Ok(mut guard) = VNDB_ENRICH_CANCEL.lock() {
        if let Some(prev) = guard.take() {
            prev.store(true, Ordering::Relaxed);
        }
        *guard = Some(cancel.clone());
    }

    tauri::async_runtime::spawn(async move {
        let total = game_ids.len();
        let mut done = 0usize;
        let mut linked = 0usize;
        let mut skipped = 0usize;

        let _ = app.emit(
            "vndb-enrichment-progress",
            VndbEnrichmentProgress {
                done: 0,
                total,
                linked: 0,
                skipped: 0,
                current_title: "Starting metadata lookup…".into(),
                active: true,
            },
        );

        let state = app.state::<AppState>();

        for game_id in game_ids {
            if cancel.load(Ordering::Relaxed) {
                break;
            }

            let game_opt = with_db(&state, |conn| {
                db::get_game(conn, &game_id).map_err(|e| e.to_string())
            })
            .ok()
            .flatten();

            let Some(game) = game_opt else {
                done += 1;
                skipped += 1;
                continue;
            };

            if game.vndb_id.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                done += 1;
                skipped += 1;
                continue;
            }

            let _ = app.emit(
                "vndb-enrichment-progress",
                VndbEnrichmentProgress {
                    done,
                    total,
                    linked,
                    skipped,
                    current_title: game.title.clone(),
                    active: true,
                },
            );

            let path = PathBuf::from(&game.path);
            let engine = engine_from_str(&game.engine);
            let mut queries = if chosen::exists(&path) {
                scanner::title_extract::discover_title(&path, &engine).1
            } else {
                vec![game.title.clone()]
            };
            if !queries.iter().any(|q| q.eq_ignore_ascii_case(&game.title)) {
                queries.insert(0, game.title.clone());
            }

            let candidates = match tokio::time::timeout(
                Duration::from_secs(12),
                vndb::suggest_matches(&queries),
            )
            .await
            {
                Ok(Ok(c)) => c,
                _ => Vec::new(),
            };

            if cancel.load(Ordering::Relaxed) {
                break;
            }

            if let Some(best) = vndb::should_auto_link(&candidates) {
                if let Ok(updated) = link_vndb_internal(&game.id, &best.id, &app, &state).await {
                    linked += 1;
                    let _ = app.emit("vndb-enrichment-item", &updated);
                } else {
                    skipped += 1;
                }
            } else {
                skipped += 1;
            }

            done += 1;
            let _ = app.emit(
                "vndb-enrichment-progress",
                VndbEnrichmentProgress {
                    done,
                    total,
                    linked,
                    skipped,
                    current_title: game.title.clone(),
                    active: done < total && !cancel.load(Ordering::Relaxed),
                },
            );

            // Polite pacing for VNDB API
            if done < total && !cancel.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(600)).await;
            }
        }

        let _ = app.emit(
            "vndb-enrichment-progress",
            VndbEnrichmentProgress {
                done,
                total,
                linked,
                skipped,
                current_title: String::new(),
                active: false,
            },
        );
    });
}

#[tauri::command]
async fn start_vndb_enrichment(
    game_ids: Option<Vec<String>>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<usize, String> {
    let ids = match game_ids {
        Some(list) if !list.is_empty() => list,
        _ => with_db(&state, |conn| {
            let all = db::get_all_games(conn).map_err(|e| e.to_string())?;
            Ok(all
                .into_iter()
                .filter(|g| g.vndb_id.as_deref().map(str::trim).unwrap_or("").is_empty())
                .map(|g| g.id)
                .collect::<Vec<_>>())
        })?,
    };
    let count = ids.len();
    if count > 0 {
        spawn_vndb_enrichment(app, ids);
    }
    Ok(count)
}

#[tauri::command]
fn cancel_vndb_enrichment() -> Result<(), String> {
    let guard = VNDB_ENRICH_CANCEL.lock().map_err(|e| e.to_string())?;
    if let Some(flag) = guard.as_ref() {
        flag.store(true, Ordering::Relaxed);
    }
    Ok(())
}

async fn commit_batch_import(
    request: BatchImportRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BatchImportSummary, String> {
    let total = request.items.len();
    if total == 0 {
        return Ok(BatchImportSummary {
            imported_games: vec![],
            failures: vec![],
            cancelled: false,
            vndb_enrichment_started: false,
        });
    }

    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut guard = BATCH_IMPORT_CANCEL.lock().map_err(|e| e.to_string())?;
        *guard = Some(cancel.clone());
    }

    let needs_library_dir = request.copy_folders || request.items.iter().any(|i| i.is_zip);
    let library_dir = if needs_library_dir {
        Some(resolve_library_path(&app, &state, None)?)
    } else {
        None
    };

    let mut imported_games: Vec<Game> = Vec::with_capacity(total);
    let mut failures: Vec<BatchImportFailure> = Vec::new();
    let mut completed = 0usize;

    let opts = GameFeatureOptions {
        sandboxed: request.sandboxed,
        managed_install: request.copy_folders,
        block_network: true,
        pinned_runtime: None,
        override_annoyances: false,
        a11y_tts: false,
        a11y_fonts: false,
        a11y_translate: false,
        auto_extract_art: false,
        tweaks: None,
    };

    for item in &request.items {
        if cancel.load(Ordering::Relaxed) {
            break;
        }

        let stage = if item.is_zip {
            "extracting"
        } else if request.copy_folders {
            "copying"
        } else {
            "importing"
        };

        let _ = app.emit(
            "batch-import-progress",
            BatchImportProgress {
                completed,
                total,
                current_title: item.title.clone(),
                stage: stage.into(),
                succeeded: imported_games.len(),
                failed: failures.len(),
                item_current: 0,
                item_total: 0,
            },
        );

        let source = PathBuf::from(item.source_path.trim());
        if !chosen::exists(&source) {
            failures.push(BatchImportFailure {
                source_path: item.source_path.clone(),
                title: item.title.clone(),
                error: format!("Source not found: {}", source.display()),
            });
            completed += 1;
            continue;
        }

        let is_new = if item.is_zip { Ok(()) } else { check_source_is_new(&state, &source).await };
        let resolved_root: Result<PathBuf, String> = if let Err(why) = is_new {
            Err(why)
        } else if item.is_zip {
            let lib = library_dir
                .clone()
                .ok_or_else(|| "Library folder not configured".to_string())?;
            let zip_src = source.clone();
            let app_prog = app.clone();
            let title_prog = item.title.clone();
            let succeeded_now = imported_games.len();
            let failed_now = failures.len();
            tauri::async_runtime::spawn_blocking(move || {
                scanner::import_zip(&zip_src, &lib, |p| {
                    let _ = app_prog.emit(
                        "batch-import-progress",
                        BatchImportProgress {
                            completed,
                            total,
                            current_title: title_prog.clone(),
                            stage: p.stage,
                            succeeded: succeeded_now,
                            failed: failed_now,
                            item_current: p.current,
                            item_total: p.total,
                        },
                    );
                })
                .map(|r| r.game_root)
            })
            .await
            .map_err(|e| format!("Import task failed: {e}"))
            .and_then(|r| r)
        } else if request.copy_folders {
            let lib = library_dir
                .clone()
                .ok_or_else(|| "Library folder not configured".to_string())?;
            let dir_src = source.clone();
            tauri::async_runtime::spawn_blocking(move || installs::copy_folder(&dir_src, &lib))
            .await
            .map_err(|e| format!("Copy task failed: {e}"))
            .and_then(|r| r)
        } else {
            let dir_src = source.clone();
            tauri::async_runtime::spawn_blocking(move || Ok(scanner::resolve_game_root(&dir_src)))
                .await
                .map_err(|e| format!("Resolve task failed: {e}"))
                .and_then(|r| r)
        };

        let game_root = match resolved_root {
            Ok(r) => r,
            Err(err) => {
                failures.push(BatchImportFailure {
                    source_path: item.source_path.clone(),
                    title: item.title.clone(),
                    error: err,
                });
                completed += 1;
                continue;
            }
        };

        let item_engine = item.engine.clone();
        let item_title = item.title.clone();
        let item_version = item.version.clone();
        let item_is_zip = item.is_zip;
        let copy_folders = request.copy_folders;
        let mut item_opts = opts.clone();
        item_opts.managed_install = item_is_zip || copy_folders;

        let prepared_game = tauri::async_runtime::spawn_blocking(move || {
            let detected = scanner::detect_engine(&game_root);
            let engine = if detected != Engine::Other {
                detected
            } else {
                let hinted = engine_from_str(&item_engine);
                if hinted != Engine::Other {
                    hinted
                } else {
                    detected
                }
            };
            let title_override = (!item_title.trim().is_empty()).then(|| item_title.trim().to_string());
            let mut game = new_game_from_import(
                &game_root,
                title_override,
                Some(engine),
                &item_opts,
            )?;
            if item_is_zip || copy_folders {
                game.managed_install = true;
            }
            if let Some(v) = item_version.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                game.version = Some(v.to_string());
            }
            Ok::<Game, String>(game)
        })
        .await
        .map_err(|e| format!("Prepare task failed: {e}"))
        .and_then(|r| r);

        let game_res = match prepared_game {
            Ok(game) => {
                let join = item.join_game_id.clone().map_or(imports::Join::Never, imports::Join::With);
                let import = imports::Import::new(game, &source, None, join);
                add_import(&app, &state, import).await
            }
            Err(e) => Err(e),
        };

        match game_res {
            Ok(saved) => imported_games.push(saved),
            Err(err) => failures.push(BatchImportFailure {
                source_path: item.source_path.clone(),
                title: item.title.clone(),
                error: err,
            }),
        }
        completed += 1;
    }

    // Optional collection assignment
    if let Some(ref cid) = request.collection_id {
        let trimmed = cid.trim();
        if !trimmed.is_empty() && !imported_games.is_empty() {
            let ids: Vec<String> = imported_games.iter().map(|g| g.id.clone()).collect();
            let _ = with_db(&state, |conn| {
                db::add_games_to_shelf_list(conn, trimmed, &ids).map_err(|e| e.to_string())
            });
        }
    }

    let cancelled = cancel.load(Ordering::Relaxed);
    if let Ok(mut guard) = BATCH_IMPORT_CANCEL.lock() {
        *guard = None;
    }

    let vndb_enrichment_started = request.auto_match_vndb && !imported_games.is_empty();
    if vndb_enrichment_started {
        let ids: Vec<String> = imported_games.iter().map(|g| g.id.clone()).collect();
        spawn_vndb_enrichment(app.clone(), ids);
    }

    let _ = app.emit(
        "batch-import-progress",
        BatchImportProgress {
            completed,
            total,
            current_title: String::new(),
            stage: "done".into(),
            succeeded: imported_games.len(),
            failed: failures.len(),
            item_current: 1,
            item_total: 1,
        },
    );

    Ok(BatchImportSummary {
        imported_games,
        failures,
        cancelled,
        vndb_enrichment_started,
    })
}

/// Replace install for an existing library card (update wizard).
async fn update_install(
    request: UpdateInstallRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    let _held = hold_title(&app_data(&app)?, &request.game_id).await?;
    let mut game = with_db(&state, |conn| {
        db::get_game(conn, &request.game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", request.game_id))
    })?;

    let source = PathBuf::from(request.source_path.trim());
    if !chosen::exists(&source) {
        return Err(format!("Source not found: {}", source.display()));
    }
    let is_zip = imports::is_zip(&source);

    let ad = app_data(&app)?;
    let library = with_db(&state, |conn| {
        db::get_setting(conn, "library_path").map_err(|e| e.to_string())
    })?;
    let library_pb = library
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let old_path = PathBuf::from(&game.path);
    let old_owned = with_db(&state, |conn| installs::owned(conn, &game))?;

    saves::history::require_closed(&game)?;
    let old_game = game.clone();
    if game.engine == "renpy" {
        capture_history(game.clone(), ad.clone(), "Before updating title").await?;
    }

    let new_root = if is_zip {
        let lib = resolve_library_path(&app, &state, None)?;
        let app_for_progress = app.clone();
        let zip_for_task = source.clone();
        let lib_for_task = lib.clone();
        let imported = tauri::async_runtime::spawn_blocking(move || {
            scanner::import_zip(&zip_for_task, &lib_for_task, |progress| {
                let _ = app_for_progress.emit("import-progress", progress);
            })
        })
        .await
        .map_err(|e| format!("Import task failed: {e}"))??;
        imported.game_root
    } else {
        if !chosen::is_dir(&source) { return Err("Choose a game folder or ZIP.".into()); }
        scanner::resolve_game_root(&source)
    };

    // Update retention policy if provided
    if let Some(policy) = request.keep_old_versions.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        game.keep_old_versions = Some(policy.to_string());
    }

    let should_keep = request.keep_old_version.unwrap_or(matches!(
        game.keep_old_versions.as_deref(),
        Some("always")
    ));

    let eng = scanner::detect_engine(&new_root);
    if game.engine != "other" && eng.as_str() != game.engine {
        return Err("The replacement does not match this title’s engine. Check the selected build.".into());
    }
    let changed = chosen::real(&old_path).unwrap_or_else(|_| old_path.clone())
        != chosen::real(&new_root).map_err(|e| e.to_string())?;
    if changed {
        if installs::overlaps(&old_path, &new_root) {
            return Err("Choose a separate install outside the current game folder.".into());
        }
        with_db(&state, |conn| {
            let games = db::get_all_games(conn).map_err(|e| e.to_string())?;
            installs::check_exclusive(&new_root, &game.id, &games)
        })?;
        saves::carry_saves(&old_path, &new_root, &eng, &ad, &game.id, is_zip)?;
    }
    game.path = new_root.to_string_lossy().into_owned();
    game.engine = eng.as_str().to_string();
    game.missing_build = false;

    if let Some(t) = request.title.filter(|s| !s.trim().is_empty()) {
        game.title = t;
    }
    if let Some(v) = request.version {
        game.version = if v.trim().is_empty() {
            scanner::title_extract::discover_version(&new_root, &eng)
        } else {
            Some(v)
        };
    } else {
        game.version = scanner::title_extract::discover_version(&new_root, &eng);
    }
    if let Some(d) = request.developer {
        game.developer = if d.trim().is_empty() { None } else { Some(d) };
    }
    if let Some(ds) = request.dev_status.filter(|s| !s.trim().is_empty()) {
        game.dev_status = ds;
    }
    if let Some(opts) = request.options.as_ref() {
        apply_options(&mut game, opts);
    }
    if let Some(u) = request.itch_url {
        game.itch_url = if u.trim().is_empty() { None } else { Some(u) };
    }
    if let Some(u) = request.patreon_url {
        game.patreon_url = if u.trim().is_empty() { None } else { Some(u) };
    }

    game.managed_install = if changed { is_zip } else { old_owned };
    finalize_sandbox(&app, &game)?;
    if changed {
        saves::history::follow_update(&old_game, &game, &ad)?;
    }
    let mut left = 0;
    let cleanup_warning = with_db(&state, |conn| {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let previous = db::get_game(&tx, &game.id).map_err(|e| e.to_string())?
            .ok_or("This title was removed during the update.")?;
        if Path::new(&previous.path) != old_path {
            return Err("The installed build changed during this update. Reload and try again.".into());
        }
        db::update_game(&tx, &game).map_err(|e| e.to_string())?;
        installs::record_owner(&tx, &game)?;
        db::resolve_installed_updates(&tx, &game.id, game.version.as_deref()).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        if changed && old_owned && !should_keep {
            let cleanup = db::get_all_games(conn).map_err(|e| e.to_string())
                .and_then(|games| installs::check_exclusive(&old_path, &game.id, &games))
                .and_then(|_| saves::remove_replaced_install(&old_path, &new_root, &eng, library_pb.as_deref(), &ad, &game.id));
            return match cleanup {
                Ok(count) => { left = count; Ok(None) }
                Err(why) => Ok(Some(why)),
            };
        }
        Ok(None)
    })?;
    if changed {
        note_install(&app, &game);
    }
    if let Some(reason) = &cleanup_warning {
        let kept = old_path.display();
        let _ = app.emit("vncove-import-warning", format!("Update installed. The previous version stays in {kept}: {reason}"));
    }
    if left > 0 {
        let _ = app.emit("vncove-files-kept", left);
    }

    if let Some(ref vndb_id) = request.vndb_id {
        if !vndb_id.trim().is_empty() && game.vndb_id.as_deref() != Some(vndb_id.trim()) {
            if let Ok(linked) = link_vndb_internal(&game.id, vndb_id.trim(), &app, &state).await {
                game = linked;
            }
        }
    }

    // Log the local install separately from remote release reports.
    let now = Utc::now().to_rfc3339();
    let kept = changed && (should_keep || !old_owned || cleanup_warning.is_some());
    let history_note = install_note(kept.then_some(old_path.as_path()));
    let _ = with_db(&state, |conn| {
        db::record_update_with_status(
            conn,
            &game.id,
            game.version.as_deref(),
            Some(&history_note),
            Some("local"),
            None,
            &now,
            "applied",
        )
        .map_err(|e| e.to_string())?;
        // Keep links in sync if URL columns changed.
        db::sync_legacy_urls_to_links(conn, &game).map_err(|e| e.to_string())
    });

    if game.auto_extract_art {
        maybe_auto_extract_art(&game, &ad);
    }
    maybe_auto_extract_music(&game, &ad);

    with_db(&state, |conn| {
        db::get_game(conn, &game.id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Failed to read game after update".into())
    })
}

#[tauri::command]
fn get_all_games(app: AppHandle, state: State<AppState>) -> Result<Vec<Game>, String> {
    let games = with_db(&state, |conn| {
        let mut games = db::get_all_games(conn).map_err(|e| e.to_string())?;
        note_added_files(conn, &mut games)?;
        Ok(games)
    })?;
    allow_game_assets(&app, &games);
    Ok(games)
}

/// The reader may put the files of a title that had only its saves into its folder. It is a normal
/// title from then on. Only such titles are looked at, so this costs nothing for the others.
fn note_added_files(conn: &rusqlite::Connection, games: &mut [Game]) -> Result<(), String> {
    for game in games.iter_mut().filter(|game| game.missing_build) {
        if saves::spark_sync::is_game_installed(Path::new(&game.path)) {
            game.missing_build = false;
            db::clear_missing_build(conn, &game.id).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
fn get_shelf_lists(state: State<AppState>) -> Result<Vec<db::ShelfList>, String> {
    with_db(&state, |conn| db::get_shelf_lists(conn).map_err(|e| e.to_string()))
}

#[tauri::command]
fn create_shelf_list(name: String, state: State<AppState>) -> Result<db::ShelfList, String> {
    with_db(&state, |conn| {
        db::create_shelf_list(conn, &name).map_err(|e| {
            if matches!(e, rusqlite::Error::QueryReturnedNoRows) {
                "Collection name is required".into()
            } else {
                e.to_string()
            }
        })
    })
}

#[tauri::command]
fn rename_shelf_list(
    id: String,
    name: String,
    state: State<AppState>,
) -> Result<db::ShelfList, String> {
    with_db(&state, |conn| {
        db::rename_shelf_list(conn, &id, &name)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("List not found: {id}"))
    })
}

#[tauri::command]
fn delete_shelf_list(id: String, state: State<AppState>) -> Result<(), String> {
    with_db(&state, |conn| db::delete_shelf_list(conn, &id).map_err(|e| e.to_string()))
}

#[tauri::command]
fn add_games_to_shelf_list(
    list_id: String,
    game_ids: Vec<String>,
    state: State<AppState>,
) -> Result<db::ShelfList, String> {
    with_db(&state, |conn| {
        db::add_games_to_shelf_list(conn, &list_id, &game_ids)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("List not found: {list_id}"))
    })
}

#[tauri::command]
fn remove_games_from_shelf_list(
    list_id: String,
    game_ids: Vec<String>,
    state: State<AppState>,
) -> Result<db::ShelfList, String> {
    with_db(&state, |conn| {
        db::remove_games_from_shelf_list(conn, &list_id, &game_ids)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("List not found: {list_id}"))
    })
}

#[tauri::command]
fn get_game(id: String, app: AppHandle, state: State<AppState>) -> Result<Option<Game>, String> {
    let game = with_db(&state, |conn| {
        let mut game = db::get_game(conn, &id).map_err(|e| e.to_string())?;
        note_added_files(conn, game.as_mut_slice())?;
        Ok(game)
    })?;
    allow_game_assets(&app, game.as_slice());
    Ok(game)
}

#[tauri::command(async)]
fn update_game(mut game: UpdateGame, app: AppHandle, state: State<AppState>) -> Result<Game, String> {
    // `toggle_game_sandbox` is the only way, because the saves have to move along.
    game.fields.remove("sandboxed");
    let ad = app_data(&app)?;
    let _held = title_lock::hold(&ad, &game.id)?;
    if game.fields.contains_key("path") || game.fields.contains_key("version") {
        saves::history::protect(&history_game(&state, &game.id)?, &ad, "Before updating title")?;
    }
    let updated = with_db(&state, |conn| {
        let g = db::apply_game_update(conn, &game)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game.id))?;
        // Mirror classic URL columns into game_links when edited.
        if game.fields.contains_key("itch_url") || game.fields.contains_key("patreon_url") {
            db::sync_legacy_urls_to_links(conn, &g).map_err(|e| e.to_string())?;
        }
        db::get_game(conn, &g.id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game.id))
    })?;
    if updated.sandboxed {
        finalize_sandbox(&app, &updated)?;
    }
    allow_game_assets(&app, std::slice::from_ref(&updated));
    Ok(updated)
}

#[tauri::command(async)]
fn delete_game(
    id: String,
    delete_mode: Option<String>,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let mode = delete_mode.unwrap_or_else(|| "game".into());
    let wipe_all = mode == "all";

    let app_data = app_data(&app)?;
    let _held = title_lock::hold(&app_data, &id)?;
    title_lock::require_closed(&app_data, &id)?;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {id}"))
    })?;

    let library = with_db(&state, |conn| {
        db::get_setting(conn, "library_path").map_err(|e| e.to_string())
    })?;
    let library_pb = library
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let game_path = PathBuf::from(&game.path);
    if wipe_all {
        with_db(&state, |conn| {
            let games = db::get_all_games(conn).map_err(|e| e.to_string())?;
            installs::check_exclusive(&game_path, &game.id, &games)?;
            let owned = installs::owned(conn, &game)?;
            saves::purge_live_saves(&game, &app_data, &games)?;
            if owned {
                saves::remove_managed_install(&game_path, library_pb.as_deref(), &app_data)?;
            }
            saves::purge_app_data_for_game(&app_data, &game.id, game.cover_image.as_deref())?;
            sandbox::purge_sandbox_for_game(&app_data, &game.id);
            art::purge_gallery(&app_data, &game.id);
            music::purge_music(&app_data, &game.id);
            Ok(())
        })?;
    } else {
        // The sandbox, the private copy and the history stay, as the reader is told.
        // A custom cover can refer to a game or user file. Only discard our own cache.
        let _ = saves::remove_covers(&app_data, &game.id);
    }

    security::approval::forget(&app_data, &id);
    installs::forget_files(&app_data, &id);
    with_db(&state, |conn| db::delete_game(conn, &id).map_err(|e| e.to_string()))
}

/// The title as it is opened now. `runtime` is an SDK that the reader wants to try: only for this
/// launch, because one that doesn't work must not stay pinned.
fn title_to_open(conn: &rusqlite::Connection, id: &str, runtime: Option<String>) -> Result<Game, String> {
    let mut game = db::get_game(conn, id).map_err(|e| e.to_string())?.ok_or_else(|| format!("Game not found: {id}"))?;
    game.pinned_runtime = runtime.or(game.pinned_runtime);
    Ok(game)
}

/// The title is open, and runs on `sdk` if it needs one.
fn note_opened(conn: &rusqlite::Connection, id: &str, sdk: Option<&Path>) -> Result<(), String> {
    let mut game = db::get_game(conn, id).map_err(|e| e.to_string())?.ok_or_else(|| "missing".to_string())?;
    game.last_played = Some(Utc::now().to_rfc3339());
    game.last_sdk = sdk.and_then(|sdk| renpy_sdk::sdk_from_path(sdk).version).or(game.last_sdk);
    if game.status == "unread" {
        game.status = "reading".into();
    }
    db::update_game(conn, &game).map_err(|e| e.to_string())
}

async fn launch_game(
    id: String,
    load_slot: Option<String>,
    approval: Option<String>,
    without_saves: Option<bool>,
    runtime: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LaunchResult, String> {
    let _ = end_play_session(&state, &id);

    let Some(mut opening) = Opening::begin(&id) else {
        return Ok(LaunchResult {
            pid: None,
            program: String::new(),
            confirmed: true,
            message: "Already opening…".into(),
            soft_confirm: true,
        });
    };
    let ad = app_data(&app)?;
    // From the check of its files until it runs, nothing else may change this title.
    let held = hold_title(&ad, &id).await?;
    let trying_sdk = runtime.is_some();
    let game = with_db(&state, |conn| title_to_open(conn, &id, runtime))?;
    if game.sandboxed {
        title_lock::require_closed(&ad, &id)?;
    }
    if game.sandboxed {
        let library = resolve_library_path(&app, &state, None)?;
        containment::check_apart(&game_files::title_folder(Path::new(&game.path)), Some(&library))?;
    }

    check_can_start(&game, &ad, get_ask_unverified(state.clone())?, approval).await?;

    let emit = |stage: &str, message: String| {
        let _ = app.emit(
            "launch-progress",
            LaunchProgressPayload {
                stage: stage.to_string(),
                message,
            },
        );
    };

    emit("prepare", "Preparing to open…".into());

    if game.sandboxed && with_db(&state, |conn| sandbox::saves_left_behind(conn, &id))?.is_some() {
        emit("prepare", "Copying your saves into the sandbox…".into());
        let (title, data) = (game.clone(), ad.clone());
        let brought = tokio::task::spawn_blocking(move || sandbox::bring_saves(&data, &title));
        let why = brought.await.map_err(|e| e.to_string())?.err();
        with_db(&state, |conn| sandbox::note_left_behind(conn, &id, why.as_deref()))?;
        if let Some(why) = why.filter(|_| without_saves != Some(true)) {
            return Err(format!("{}: {why}", sandbox::SAVES_LEFT_BEHIND));
        }
    }

    if game.engine == "renpy" {
        emit("prepare", "Making a safety copy…".into());
        capture_history(game.clone(), ad.clone(), "Before you played").await?;
    }

    if game.sandboxed {
        emit("sandbox", "Setting up sandbox…".into());
    }
    let (title, data) = (game.clone(), ad.clone());
    let plan = tokio::task::spawn_blocking(move || launch_plan::LaunchPlan::new(&title, &data, load_slot))
        .await
        .map_err(|e| e.to_string())??;
    emit("engine", format!("Starting {}…", cores::get_by_str(&game.engine).label()));

    emit("spawn", "Starting process…".into());
    let mut spawned = plan.start()?;
    drop(held);
    emit(
        "spawn",
        if let Some(pid) = spawned.pid {
            format!("Process started (pid {pid})")
        } else {
            format!("Opened via system launcher · {}", spawned.program)
        },
    );

    let opened = launch_wait::until_open(&mut spawned.pid, &game.path, |message| emit("confirm", message.into())).await;
    let message = opened.message().to_string();
    emit("confirm", message.clone());

    // "confirmed" for the frontend means "ok to show Running" — never on bare spawn.
    let open_ok = matches!(opened, Opened::Ready | Opened::Running);
    opening.opened = open_ok;

    // Session + last_played only when we actually believe the title is up.
    // Starting a session on bare spawn inflated playtime on failed opens.
    if open_ok {
        start_play_session(&game.id);
        // One that is only being tried isn't what the title runs on.
        let sdk = spawned.runtime.filter(|_| !trying_sdk);
        let _ = with_db(&state, |conn| note_opened(conn, &id, sdk.as_deref()));
    }

    Ok(LaunchResult {
        pid: spawned.pid,
        program: spawned.program,
        confirmed: open_ok,
        soft_confirm: opened == Opened::Running,
        message,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LaunchResult {
    pub pid: Option<u32>,
    pub program: String,
    pub confirmed: bool,
    pub soft_confirm: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LaunchProgressPayload {
    pub stage: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ImportLibraryMatch {
    pub game: Game,
    pub match_kind: String,
    pub score: f64,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct FindImportMatchesRequest {
    pub source_path: String,
    pub title: Option<String>,
    pub vndb_id: Option<String>,
    pub version: Option<String>,
}

#[tauri::command]
fn find_import_matches(
    request: FindImportMatchesRequest,
    state: State<AppState>,
) -> Result<Vec<ImportLibraryMatch>, String> {
    let games = with_db(&state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))?;
    let mut out: Vec<ImportLibraryMatch> = Vec::new();

    let src = PathBuf::from(request.source_path.trim());
    let src_canon = chosen::real(&src).unwrap_or(src.clone());
    let src_norm = src_canon.to_string_lossy().to_lowercase();
    let title_key = request
        .title
        .as_deref()
        .map(scanner::title_extract::normalize_key)
        .filter(|k| k.len() >= 3);
    let vndb = request
        .vndb_id
        .as_deref()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let (req_base, req_is_demo) = request
        .title
        .as_deref()
        .map(scanner::title_extract::parse_title_demo_status)
        .unwrap_or_else(|| (String::new(), false));
    let req_base_key = scanner::title_extract::normalize_key(&req_base);

    for g in games {
        // Path: exact or same install directory
        let gpath = PathBuf::from(&g.path);
        let gcanon = chosen::real(&gpath).unwrap_or(gpath.clone());
        let g_norm = gcanon.to_string_lossy().to_lowercase();
        if !src_norm.is_empty()
            && (g_norm == src_norm
                || src_norm.starts_with(&format!("{g_norm}/"))
                || g_norm.starts_with(&format!("{src_norm}/")))
        {
            out.push(ImportLibraryMatch {
                game: g.clone(),
                match_kind: "path".into(),
                score: 1.0,
                reason: "Same folder is already in your library".into(),
            });
            continue;
        }

        // Demo vs Full Release detection:
        let (g_base, g_is_demo) = scanner::title_extract::parse_title_demo_status(&g.title);
        let g_base_key = scanner::title_extract::normalize_key(&g_base);
        if !req_base_key.is_empty() && req_base_key.len() >= 3 && req_base_key == g_base_key {
            if g_is_demo && !req_is_demo {
                // Existing game is a DEMO, incoming is the FULL RELEASE!
                out.push(ImportLibraryMatch {
                    game: g.clone(),
                    match_kind: "demo_upgrade".into(),
                    score: 0.98,
                    reason: format!(
                        "Full release of '{}' (Demo currently in library). Upgrade and carry over progress?",
                        g.title
                    ),
                });
                continue;
            } else if !g_is_demo && req_is_demo {
                // Existing game is FULL, incoming is a DEMO
                out.push(ImportLibraryMatch {
                    game: g.clone(),
                    match_kind: "demo_companion".into(),
                    score: 0.94,
                    reason: format!(
                        "Demo version of '{}' (Full release already in your library)",
                        g.title
                    ),
                });
                continue;
            }
        }

        if let (Some(ref want), Some(ref have)) = (&vndb, &g.vndb_id) {
            if want.eq_ignore_ascii_case(have) {
                out.push(ImportLibraryMatch {
                    game: g.clone(),
                    match_kind: "vndb".into(),
                    score: 0.95,
                    reason: "Same VNDB id already in your library".into(),
                });
                continue;
            }
        }

        if let Some(ref tk) = title_key {
            let existing = scanner::title_extract::normalize_key(&g.title);
            if existing.is_empty() {
                continue;
            }
            if existing == *tk {
                let mut score = 0.90;
                let mut match_kind = "duplicate".to_string();
                let mut reason = "Same title already installed in your library".to_string();
                if let (Some(ref nv), Some(ref ov)) = (&request.version, &g.version) {
                    if !nv.is_empty() && nv != ov {
                        score = 0.93;
                        match_kind = "update".to_string();
                        reason = format!(
                            "Same title in library (v{ov}). This source is build v{nv}"
                        );
                    } else if !nv.is_empty() && nv == ov {
                        score = 0.96;
                        match_kind = "duplicate".to_string();
                        reason = "Same title and version already installed in your library".into();
                    }
                }
                out.push(ImportLibraryMatch {
                    game: g.clone(),
                    match_kind,
                    score,
                    reason,
                });
                continue;
            }
            // Partial: one key contains the other (long enough)
            if tk.len() >= 6
                && existing.len() >= 6
                && (tk.contains(existing.as_str()) || existing.contains(tk.as_str()))
            {
                out.push(ImportLibraryMatch {
                    game: g.clone(),
                    match_kind: "title".into(),
                    score: 0.72,
                    reason: "Similar title already in your library".into(),
                });
            }
        }
    }

    out.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // Cap to top unique game ids
    let mut seen = std::collections::HashSet::new();
    out.retain(|m| seen.insert(m.game.id.clone()));
    out.truncate(6);
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UpgradeDemoResult {
    pub game: Game,
    pub saves_transferred: usize,
    pub backups_transferred: usize,
    pub play_time_transferred_secs: i64,
    pub demo_archived: bool,
}

#[tauri::command]
fn upgrade_demo_to_full(
    demo_game_id: String,
    full_game_path: String,
    archive_demo: Option<bool>,
    app: AppHandle,
    state: State<AppState>,
) -> Result<UpgradeDemoResult, String> {
    let should_archive = archive_demo.unwrap_or(true);
    let app_data = app_data(&app)?;

    let demo_game = with_db(&state, |conn| {
        db::get_game(conn, &demo_game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Demo game not found: {demo_game_id}"))
    })?;

    let p = PathBuf::from(&full_game_path);
    let opts = GameFeatureOptions {
        sandboxed: demo_game.sandboxed,
        block_network: demo_game.block_network,
        ..Default::default()
    };
    let mut full_game = new_game_from_import(&p, None, None, &opts)?;

    full_game.play_time_secs = demo_game.play_time_secs;
    full_game.last_played = demo_game.last_played.clone();
    full_game.last_sdk = demo_game.last_sdk.clone();
    if demo_game.status == "reading" || demo_game.status == "finished" {
        full_game.status = "reading".into();
    }
    if full_game.cover_image.is_none() {
        full_game.cover_image = demo_game.cover_image.clone();
    }
    if full_game.vndb_id.is_none() {
        full_game.vndb_id = demo_game.vndb_id.clone();
    }
    if full_game.rating.is_none() {
        full_game.rating = demo_game.rating;
    }
    if full_game.notes.is_none() {
        full_game.notes = demo_game.notes.clone();
    }

    let full_game = with_db(&state, |conn| {
        db::add_game(conn, &full_game).map_err(|e| e.to_string())?;
        db::get_game(conn, &full_game.id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Failed to read back full game".into())
    })?;

    finalize_sandbox(&app, &full_game)?;

    let migration = saves::copy_saves_between_games(&app_data, &demo_game, &full_game)?;

    if should_archive {
        let _ = with_db(&state, |conn| {
            let mut fields = serde_json::Map::new();
            fields.insert("status".to_string(), serde_json::Value::String("finished".into()));
            let update = UpdateGame {
                id: demo_game.id.clone(),
                fields,
            };
            let _ = db::apply_game_update(conn, &update);
            let _ = db::add_tag_to_game(conn, &demo_game.id, "Demo (Archived)");
            Ok(())
        });
    }

    let link = db::GameLink {
        id: Uuid::new_v4().to_string(),
        game_id: full_game.id.clone(),
        provider: "shelf".into(),
        url: format!("shelf://game/{}", demo_game.id),
        label: Some("Demo Version".into()),
        role: "related".into(),
        check_mode: "none".into(),
        extra_json: None,
        is_primary_update: false,
    };
    let _ = with_db(&state, |conn| db::add_game_link(conn, &link).map_err(|e| e.to_string()));

    Ok(UpgradeDemoResult {
        game: full_game,
        saves_transferred: migration.saves_copied,
        backups_transferred: migration.backups_copied,
        play_time_transferred_secs: demo_game.play_time_secs,
        demo_archived: should_archive,
    })
}

#[tauri::command(async)]
fn transfer_game_saves(
    source_game_id: String,
    target_game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<saves::SaveMigrationSummary, String> {
    let app_data = app_data(&app)?;
    let _held = title_lock::hold(&app_data, &target_game_id)?;
    let (src, tgt) = with_db(&state, |conn| {
        let s = db::get_game(conn, &source_game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Source game not found: {source_game_id}"))?;
        let t = db::get_game(conn, &target_game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Target game not found: {target_game_id}"))?;
        Ok((s, t))
    })?;
    if tgt.engine == "renpy" { saves::history::require_closed(&tgt)?; }
    saves::history::protect(&tgt, &app_data, "Before transferring saves")?;
    saves::copy_saves_between_games(&app_data, &src, &tgt)
}

#[tauri::command(async)]
fn title_is_running(pid: Option<u32>, game_path: String) -> bool {
    cores::host::title_is_running(pid, &game_path)
}

#[tauri::command(async)]
fn title_appears_ready(pid: Option<u32>, game_path: String) -> bool {
    cores::host::title_appears_ready(pid, &game_path)
}

fn history_game(state: &State<AppState>, id: &str) -> Result<Game, String> {
    with_db(state, |conn| db::get_game(conn, id).map_err(|e| e.to_string())?
        .ok_or_else(|| "Title no longer exists.".into()))
}

/// Have a title to oneself; see `title_lock`. What it guards has to be looked up afterwards.
async fn hold_title(ad: &Path, id: &str) -> Result<title_lock::TitleLock, String> {
    let (ad, id) = (ad.to_path_buf(), id.to_string());
    tokio::task::spawn_blocking(move || title_lock::hold(&ad, &id)).await.map_err(|e| e.to_string())?
}

/// The caller holds the title.
async fn capture_history(game: Game, ad: PathBuf, reason: &'static str) -> Result<(), String> {
    if game.engine != "renpy" { return Ok(()); }
    tokio::task::spawn_blocking(move || saves::history::protect(&game, &ad, reason))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn history_screenshot(game_id: String, moment: i64, index: usize,
    app: AppHandle, state: State<'_, AppState>) -> Result<tauri::ipc::Response, String> {
    let game = history_game(&state, &game_id)?;
    let ad = app_data(&app)?;
    tokio::task::spawn_blocking(move || saves::history::screenshot(&game, &ad, moment, index))
        .await.map_err(|e| e.to_string())?.map(tauri::ipc::Response::new)
}

async fn save_history(game_id: String, action: String, moment: Option<i64>, index: Option<usize>,
    app: AppHandle, state: State<'_, AppState>) -> Result<saves::history::Listing, String> {
    let ad = app_data(&app)?;
    let _held = hold_title(&ad, &game_id).await?;
    let game = history_game(&state, &game_id)?;
    tokio::task::spawn_blocking(move || saves::history::run(&game, &ad, &action, moment.unwrap_or_default(), index))
        .await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn end_play_session_cmd(game_id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    end_play_session(&state, &game_id)?;
    let ad = app_data(&app)?;
    let _held = hold_title(&ad, &game_id).await?;
    capture_history(history_game(&state, &game_id)?, ad, "After you played").await
}

#[tauri::command]
async fn heartbeat_play_session(game_id: String, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    checkpoint_play_session(&state, &game_id)?;
    let ad = app_data(&app)?;
    let _held = hold_title(&ad, &game_id).await?;
    capture_history(history_game(&state, &game_id)?, ad, "During play").await
}

/// Edit a journal entry's length and notes, keeping the game's total time read in step.
#[tauri::command]
fn update_reading_session_cmd(
    id: String,
    duration_secs: i64,
    notes: Option<String>,
    state: State<AppState>,
) -> Result<(), String> {

    let notes = notes.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    with_db(&state, |conn| {
        let existing = db::get_reading_session(conn, &id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "That reading session no longer exists.".to_string())?;
        if duration_secs != existing.duration_secs {
            validate_manual_duration(duration_secs)?;
        }
        db::update_reading_session(conn, &id, duration_secs, notes.as_deref()).map_err(|e| e.to_string())?;

        let delta = duration_secs - existing.duration_secs;
        if delta != 0 {
            if let Some(mut g) = db::get_game(conn, &existing.game_id).map_err(|e| e.to_string())? {
                g.play_time_secs = g.play_time_secs.saturating_add(delta).max(0);
                db::update_game(conn, &g).map_err(|e| e.to_string())?;
            }
            // If this entry is still being extended by a running session, keep its tally in step.
            if let Ok(mut rows) = OPEN_SESSION_ROWS.lock() {
                if let Some((row_id, logged)) = rows.as_mut().and_then(|m| m.get_mut(&existing.game_id)) {
                    if *row_id == id {
                        *logged = duration_secs;
                    }
                }
            }
        }
        Ok(())
    })
}

#[derive(serde::Deserialize)]
struct AdoptVersionItem {
    game_id: String,
    version: String,
}

/// Record the version found online as the installed version for titles that have none.
/// Returns how many titles were updated.
#[tauri::command]
fn adopt_all_remote_versions(items: Vec<AdoptVersionItem>, state: State<AppState>) -> Result<usize, String> {
    with_db(&state, |conn| {
        let mut adopted = 0;
        for item in &items {
            let version = item.version.trim();
            if version.is_empty() {
                continue;
            }
            let Some(mut game) = db::get_game(conn, &item.game_id).map_err(|e| e.to_string())? else {
                continue;
            };
            // Never overwrite a version the library already knows.
            if game.version.as_deref().map(|v| !v.trim().is_empty()).unwrap_or(false) {
                continue;
            }
            game.version = Some(version.to_string());
            db::update_game(conn, &game).map_err(|e| e.to_string())?;
            // The "update" was just the version we now consider installed.
            db::resolve_pending_updates(conn, &game.id).map_err(|e| e.to_string())?;
            adopted += 1;
        }
        Ok(adopted)
    })
}

#[derive(serde::Serialize)]
struct RescanVersionGame {
    id: String,
    title: String,
    version: String,
}

#[derive(serde::Serialize)]
struct RescanVersionsResult {
    scanned: usize,
    updated: usize,
    games: Vec<RescanVersionGame>,
}

/// Rescan library titles on disk to discover missing (or all, when `force` is true) versions.
#[tauri::command]
fn rescan_missing_versions(
    force: Option<bool>,
    state: State<AppState>,
) -> Result<RescanVersionsResult, String> {
    let force = force.unwrap_or(false);
    let games = with_db(&state, |conn| {
        db::get_all_games(conn).map_err(|e| e.to_string())
    })?;

    let mut scanned = 0usize;
    let mut updates: Vec<(db::Game, String)> = Vec::new();

    for mut game in games {
        let has_version = game
            .version
            .as_deref()
            .map(|v| !v.trim().is_empty())
            .unwrap_or(false);
        if has_version && !force {
            continue;
        }
        let path = PathBuf::from(&game.path);
        if game.path.trim().is_empty() || !chosen::exists(&path) {
            continue;
        }
        scanned += 1;
        let engine = Engine::from_str(&game.engine).unwrap_or(Engine::Other);
        if let Some(found) = scanner::title_extract::discover_version(&path, &engine) {
            let trimmed = found.trim().to_string();
            if !trimmed.is_empty() && game.version.as_deref() != Some(trimmed.as_str()) {
                game.version = Some(trimmed.clone());
                updates.push((game, trimmed));
            }
        }
    }

    let mut updated_games = Vec::with_capacity(updates.len());
    if !updates.is_empty() {
        with_db(&state, |conn| {
            for (game, version) in updates {
                db::update_game(conn, &game).map_err(|e| e.to_string())?;
                updated_games.push(RescanVersionGame {
                    id: game.id,
                    title: game.title,
                    version,
                });
            }
            Ok(())
        })?;
    }

    Ok(RescanVersionsResult {
        scanned,
        updated: updated_games.len(),
        games: updated_games,
    })
}

fn validate_manual_duration(seconds: i64) -> Result<(), String> {
    if !(60..=86_400).contains(&seconds) || seconds % 60 != 0 {
        return Err("Enter a whole number of minutes from 1 to 1,440.".into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn manual_duration_bounds() {
    for bad in [-60, 0, 1, 61, 86_460] {
        assert!(validate_manual_duration(bad).is_err());
    }
    for valid in [60, 1800, 86_400] {
        assert!(validate_manual_duration(valid).is_ok());
    }
}

#[tauri::command]
fn log_reading_session(
    session: db::ReadingSession,
    state: State<AppState>,
) -> Result<(), String> {
    validate_manual_duration(session.duration_secs)?;
    with_db(&state, |conn| {
        let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
        let mut game = db::get_game(&tx, &session.game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Choose a title in your library.".to_string())?;
        db::log_reading_session(&tx, &session).map_err(|e| e.to_string())?;
        game.play_time_secs = game.play_time_secs.saturating_add(session.duration_secs);
        db::update_game(&tx, &game).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn list_reading_sessions(
    game_id: Option<String>,
    limit: Option<usize>,
    state: State<AppState>,
) -> Result<Vec<db::ReadingSession>, String> {
    with_db(&state, |conn| {
        db::list_reading_sessions(conn, game_id.as_deref(), limit.unwrap_or(50)).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn delete_reading_session(
    id: String,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        // Removing an entry also removes its time from the game's total (the Journal says so).
        if let Some(session) = db::get_reading_session(conn, &id).map_err(|e| e.to_string())? {
            if let Some(mut g) = db::get_game(conn, &session.game_id).map_err(|e| e.to_string())? {
                g.play_time_secs = g.play_time_secs.saturating_sub(session.duration_secs).max(0);
                db::update_game(conn, &g).map_err(|e| e.to_string())?;
            }
        }
        db::delete_reading_session(conn, &id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn update_reading_session_notes(
    id: String,
    notes: Option<String>,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::update_reading_session_notes(conn, &id, notes.as_deref()).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn list_game_characters(
    game_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<db::GameCharacter>, String> {
    with_db(&state, |conn| {
        db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
async fn refresh_game_characters(
    game_id: String,
    state: State<'_, AppState>,
) -> Result<Vec<db::GameCharacter>, String> {
    let (vndb_id_opt, title) = with_db(&state, |conn| {
        let game = db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Game not found".to_string())?;
        Ok((game.vndb_id, game.title))
    })?;

    let vndb_id = match vndb_id_opt {
        Some(vid) if !vid.trim().is_empty() => vid,
        _ => return with_db(&state, |conn| {
            db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())
        }),
    };

    match vndb::fetch_characters(&vndb_id).await {
        Ok(vchars) => {
            let db_chars: Vec<db::GameCharacter> = vchars.into_iter().enumerate().map(|(i, c)| {
                db::GameCharacter {
                    id: format!("{}-{}", game_id, c.id),
                    game_id: game_id.clone(),
                    vndb_id: Some(c.id),
                    name: c.name,
                    original_name: c.original_name,
                    role: c.role,
                    voice_actor: c.voice_actor,
                    description: c.description,
                    image_url: c.image_url,
                    blood_type: c.blood_type,
                    height: c.height,
                    spoiler_level: 0,
                    notes: None,
                    sort_order: i as i64,
                    aliases: None,
                    revealed_name: None,
                    is_met: false,
                    user_notes: None,
                    pinned_save_id: None,
                }
            }).collect();

            with_db(&state, |conn| {
                // Keep what VNDB doesn't know: characters found by a local scan or added by
                // hand, plus local portraits / met status for the ones VNDB does list.
                let kept: Vec<db::GameCharacter> = db::list_game_characters(conn, &game_id)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|c| c.vndb_id.is_none())
                    .collect();
                let merged = cast::merge_cast(db_chars, kept);
                db::save_game_characters(conn, &game_id, &merged).map_err(|e| e.to_string())?;
                db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())
            })
        }
        Err(e) => {
            eprintln!("Failed to fetch VNDB characters for {}: {}", title, e);
            Err(format!("Couldn't reach VNDB for the character list: {e}"))
        }
    }
}

/// Read the cast out of the game's own files and merge it into the dossier.
#[tauri::command]
async fn scan_game_characters(
    on_progress: tauri::ipc::Channel<(String, usize, usize)>,
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<db::GameCharacter>, String> {
    let _guard = portrait_refresh::SCAN_LOCK.lock().await;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    if !cores::get(eng.clone()).capabilities().character_scan {
        return Err("Scanning game files for characters is not supported for this engine yet.".into());
    }
    let ad = app_data(&app)?;
    let gid = game_id.clone();
    let report = move |stage: &str, done: usize, total: usize| {
        let _ = on_progress.send((stage.to_owned(), done, total));
    };
    let notify = report.clone();
    let scanned = tokio::task::spawn_blocking(move || {
        let core = cores::get(engine_from_str(&game.engine));
        core.extract_characters_with_progress(
            &cores::SaveCtx::of(&game, &ad),
            &[art::gallery_dir(&ad, &gid)],
            Some(&art::portrait_cache_dir(&ad, &gid)),
            &notify,
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    let cores::CharacterScan { characters: scanned, script_length } = scanned;
    let verified = scanned.iter().any(|c| c.is_met && c.role != "protagonist");
    report("Saving characters", 0, 0);
    if let Some(est) = &script_length {
        let _ = with_db(&state, |conn| {
            db::set_game_script_length(conn, &game_id, Some((est.minutes as i64, est.word_count as i64)))
                .map_err(|e| e.to_string())
        });
    }

    if scanned.is_empty() {
        return Err(
            "No character definitions were found in this game's scripts. This game may use encrypted or custom-packed archives, or define characters outside standard Ren'Py scripts."
                .into(),
        );
    }

    with_db(&state, |conn| {
        // Previous scan results are replaced by this scan; VNDB and manual entries stay
        // and are enriched with what the scan found.
        let previous = db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())?;
        let (old, kept): (Vec<_>, Vec<_>) = previous.into_iter().partition(cast::is_local_scan);
        let core = cores::get(eng);
        let merged = cast::merge_cast(kept, scanned);
        let mut redirects = std::collections::HashMap::new();
        for row in old {
            let Some(name) = core.former_speaker_target(&row) else { continue };
            let mut matches = merged.iter().filter(|c| c.name.eq_ignore_ascii_case(name));
            if let Some(target) = matches.next() {
                if matches.next().is_none() {
                    redirects.insert(row.id, target.id.clone());
                }
            }
        }
        db::save_cast_with_redirects(conn, &game_id, &merged, &redirects, verified).map_err(|e| e.to_string())?;
        db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn upsert_game_character(
    character: db::GameCharacter,
    state: State<AppState>,
) -> Result<(), String> {
    if character.name.trim().is_empty() {
        return Err("A character needs a name.".into());
    }
    with_db(&state, |conn| {
        db::upsert_game_character(conn, &character).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn update_character_notes(
    id: String,
    user_notes: Option<String>,
    state: State<AppState>,
) -> Result<(), String> {
    let cleaned = user_notes.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
    with_db(&state, |conn| {
        db::update_character_user_notes(conn, &id, cleaned.as_deref()).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn toggle_character_met(id: String, is_met: bool, state: State<AppState>) -> Result<(), String> {
    with_db(&state, |conn| {
        db::set_character_met(conn, &id, is_met).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn delete_game_character(
    id: String,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::delete_game_character(conn, &id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn clear_game_characters(
    game_id: String,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::clear_game_characters(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn pin_character_save(
    id: String,
    save_slot_id: Option<String>,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::pin_character_save(conn, &id, save_slot_id.as_deref()).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn get_daily_reading_stats(
    days: Option<i64>,
    state: State<AppState>,
) -> Result<Vec<db::DailyReadingStat>, String> {
    with_db(&state, |conn| {
        db::get_daily_reading_stats(conn, days.unwrap_or(30)).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn list_game_routes(
    game_id: String,
    state: State<AppState>,
) -> Result<Vec<db::GameRoute>, String> {
    with_db(&state, |conn| {
        db::list_game_routes(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn upsert_game_route(
    route: db::GameRoute,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::upsert_game_route(conn, &route).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn delete_game_route(
    id: String,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::delete_game_route(conn, &id).map_err(|e| e.to_string())
    })
}

/// Clear every route and decision tracked for a game. Returns what was removed so the
/// reader can undo it.
#[tauri::command]
fn clear_game_routes(game_id: String, state: State<AppState>) -> Result<db::RouteSnapshot, String> {
    with_db(&state, |conn| db::clear_game_routes(conn, &game_id).map_err(|e| e.to_string()))
}

/// Store routes and decisions together: all of them, or none if anything fails.
#[tauri::command]
fn save_game_routes_batch(
    game_id: String,
    routes: Vec<db::GameRoute>,
    choices: Vec<db::GameRouteChoice>,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::save_game_routes_batch(conn, &game_id, &db::RouteSnapshot { routes, choices }).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn list_game_route_choices(
    game_id: String,
    state: State<AppState>,
) -> Result<Vec<db::GameRouteChoice>, String> {
    with_db(&state, |conn| {
        db::list_game_route_choices(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn upsert_game_route_choice(
    choice: db::GameRouteChoice,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::upsert_game_route_choice(conn, &choice).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn delete_game_route_choice(
    id: String,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::delete_game_route_choice(conn, &id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn set_game_route_spoiler_policy(
    game_id: String,
    policy: Option<String>,
    state: State<AppState>,
) -> Result<(), String> {
    let policy = match policy.as_deref() {
        None => None,
        Some(p @ ("off" | "marked" | "unreached")) => Some(p),
        Some(other) => return Err(format!("Unknown spoiler setting: {other}")),
    };
    with_db(&state, |conn| {
        db::set_game_route_spoiler_policy(conn, &game_id, policy).map_err(|e| e.to_string())
    })
}

/// Longest manual length accepted: 1,000 hours.
const MAX_LENGTH_OVERRIDE_MINUTES: i64 = 60_000;

/// Set (`minutes`) or clear (`None`) the reader's own typical length for a game. It takes
/// precedence over the VNDB length and the script estimate.
#[tauri::command]
fn set_game_length_override(
    game_id: String,
    minutes: Option<i64>,
    state: State<AppState>,
) -> Result<db::Game, String> {
    if let Some(m) = minutes {
        if !(1..=MAX_LENGTH_OVERRIDE_MINUTES).contains(&m) {
            return Err("Length must be between 1 minute and 1,000 hours.".into());
        }
    }
    with_db(&state, |conn| {
        db::set_game_length_override(conn, &game_id, minutes).map_err(|e| e.to_string())?;
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })
}

/// Set (`minutes`) or clear (`None`) story time credited on top of tracked play time, for
/// reading done outside VNCove or a skip to catch up. Negative values subtract.
#[tauri::command]
fn set_game_progress_offset(
    game_id: String,
    minutes: Option<f64>,
    state: State<AppState>,
) -> Result<db::Game, String> {
    if let Some(m) = minutes {
        if !m.is_finite() || m.abs() > MAX_LENGTH_OVERRIDE_MINUTES as f64 {
            return Err("Progress adjustment is out of range.".into());
        }
    }
    with_db(&state, |conn| {
        db::set_game_progress_offset(conn, &game_id, minutes).map_err(|e| e.to_string())?;
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })
}

/// Estimate a game's story length from its own script and store it on the game.
#[tauri::command]
async fn estimate_game_script_length(
    game_id: String,
    state: State<'_, AppState>,
) -> Result<cores::renpy::ScriptLengthEstimate, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let estimate = tokio::task::spawn_blocking(move || {
        cores::get(engine_from_str(&game.engine)).estimate_script_length(Path::new(&game.path))
    })
    .await
    .map_err(|e| e.to_string())??
    .ok_or_else(|| {
        "No readable story text was found in this game's scripts. This game may use encrypted or custom-packed archives. You can set the length by hand instead."
            .to_string()
    })?;

    with_db(&state, |conn| {
        db::set_game_script_length(
            conn,
            &game_id,
            Some((estimate.minutes as i64, estimate.word_count as i64)),
        )
        .map_err(|e| e.to_string())
    })?;
    Ok(estimate)
}

/// Whether the game ships protected/encrypted archives that VNCove intentionally does not decrypt.
#[tauri::command]
async fn game_has_protected_archives(
    game_id: String,
    state: State<'_, AppState>,
) -> Result<bool, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    tokio::task::spawn_blocking(move || {
        let core = cores::get(engine_from_str(&game.engine));
        let game_path = PathBuf::from(&game.path);
        core.has_protected_archives(&game_path)
    })
    .await
    .map_err(|e| e.to_string())
}

/// Draft a route map from a Ren'Py game's scripts. Nothing is stored: the reader reviews
/// the proposal and chooses what to add.
#[tauri::command]
async fn scan_game_routes(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<cores::renpy::routes::RouteMap, String> {
    let (game, characters) = with_db(&state, |conn| {
        let game = db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))?;
        let characters = db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())?;
        Ok((game, characters))
    })?;
    if !matches!(engine_from_str(&game.engine), Engine::RenPy) {
        return Err("Scanning routes from game files is only supported for Ren'Py games.".to_string());
    }
    let cast = cores::renpy::routes::cast_from_characters(characters);
    let ad = app_data(&app)?;
    tokio::task::spawn_blocking(move || {
        cores::renpy::routes::map_routes(&cores::SaveCtx::of(&game, &ad), &cast)
    })
    .await
    .map_err(|e| e.to_string())?
    .ok_or_else(|| {
        "No readable scripts were found. This game may use encrypted or custom-packed archives. You can add routes by hand instead."
            .to_string()
    })
}

/// The game's routes with progress, and every choice in its script with whether the reader
/// has reached it. Worked out from the scripts each time (cached), never stored.
#[tauri::command]
async fn get_route_guide(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<cores::renpy::routes::RouteMap>, String> {
    let (game, characters) = with_db(&state, |conn| {
        let game = db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))?;
        let characters = db::list_game_characters(conn, &game_id).map_err(|e| e.to_string())?;
        Ok((game, characters))
    })?;
    if !matches!(engine_from_str(&game.engine), Engine::RenPy) {
        return Ok(None);
    }
    let cast = cores::renpy::routes::cast_from_characters(characters);
    let ad = app_data(&app)?;
    tokio::task::spawn_blocking(move || {
        cores::renpy::routes::map_routes(&cores::SaveCtx::of(&game, &ad), &cast)
    })
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_cores_catalog() -> Vec<cores::CoreInfo> {
    cores::catalog()
}

const GET_SAVES_TIMEOUT: Duration = Duration::from_secs(15);
#[cfg(target_os = "macos")]
const SPARK_DETECT_TIMEOUT: Duration = Duration::from_secs(5);

async fn run_blocking_with_timeout<T, F>(
    timeout: Duration,
    timeout_msg: &'static str,
    work: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, String> + Send + 'static,
{
    tokio::time::timeout(timeout, tokio::task::spawn_blocking(work))
        .await
        .map_err(|_| timeout_msg.to_string())?
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn get_saves(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<saves::SavesListing, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;

    let left_behind = match game.sandboxed {
        true => with_db(&state, |conn| sandbox::saves_left_behind(conn, &game_id))?,
        false => None,
    };

    let eng = engine_from_str(&game.engine);
    let app_data = app.path().app_data_dir().ok();

    run_blocking_with_timeout(GET_SAVES_TIMEOUT, "Timed out while loading saves.", move || {
        let core = cores::get(eng.clone());
        let game_path = PathBuf::from(&game.path);
        let ctx = cores::SaveCtx {
            game_id: &game_id,
            game_path: &game_path,
            sandboxed: game.sandboxed,
            app_data: app_data.as_deref(),
        };

        let save_dirs: Vec<String> = core
            .save_dirs(&ctx)
            .into_iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();

        let mut slots = core.list_slots(&ctx);

        if let Some(ref ad) = app_data {
            let backup_dir = saves::game_backup_dir(ad, &game_id);
            let backups = saves::list_saves(&backup_dir);
            slots.extend(saves::saves_to_slots(&game_id, &backups, true).into_iter().map(|mut slot| {
                slot.display_name = slot.display_name.or_else(|| core.backup_slot_id(&slot.slot_name));
                slot
            }));
        }

        slots.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));

        let caps = core.capabilities();
        let note = if let Some(why) = left_behind {
            Some(format!(
                "Saves from before the sandbox couldn’t be copied into it: {why}. VNCove tries again when you open the title."
            ))
        } else if !caps.saves_supported {
            Some("This engine isn’t fully supported for saves yet.".into())
        } else if slots.is_empty() {
            Some(if save_dirs.is_empty() {
                "No known save locations for this engine.".into()
            } else {
                format!(
                    "No saves found. Looked in: {}",
                    save_dirs.join("; ")
                )
            })
        } else {
            None
        };

        let sandbox_root = app_data
            .as_deref()
            .map(|ad| sandbox::sandbox_root(ad, &game_id));
        let save_location =
            saves::latest_save_location(&slots, sandbox_root.as_deref(), &game_path);

        Ok(saves::SavesListing {
            slots,
            save_dirs,
            engine: eng.as_str().to_string(),
            capabilities: caps,
            note,
            save_location,
        })
    })
    .await
}

#[tauri::command]
async fn detect_spark_sync_status(
    game_id: String,
    custom_path: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<saves::spark_sync::SparkSyncStatus, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (game_id, custom_path, app, state);
        return Ok(saves::spark_sync::SparkSyncStatus {
            icloud_detected: false,
            detected_path: None,
            remote_save_count: 0,
            local_save_count: 0,
        });
    }

    #[cfg(target_os = "macos")]
    {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;
    let library = library_titles(&state)?;

    let eng = engine_from_str(&game.engine);
    let app_data = app.path().app_data_dir().ok();

    run_blocking_with_timeout(
        SPARK_DETECT_TIMEOUT,
        "Timed out while checking iCloud Spark status.",
        move || {
            let core = cores::get(eng);
            let game_path = PathBuf::from(&game.path);
            let ctx = cores::SaveCtx {
                game_id: &game_id,
                game_path: &game_path,
                sandboxed: game.sandboxed,
                app_data: app_data.as_deref(),
            };

            let local_save_count = core.list_slots(&ctx).len();

            let spark_root = saves::spark_sync::sync_root(custom_path)?;
            let (icloud_detected, detected_path, remote_save_count) = if let Some(root) = spark_root {
                let game_spark_dir = saves::spark_sync::resolve_spark_game_saves_dir(&root, &game.title, &library);
                let remote_count = GameFiles::default()
                    .and(&root)
                    .items(&game_spark_dir)
                    .iter()
                    .filter(|item| item.is_file() && saves::spark_sync::is_live_slot_name(&item.name()))
                    .count();
                (
                    true,
                    Some(game_spark_dir.to_string_lossy().into_owned()),
                    remote_count,
                )
            } else {
                (false, None, 0)
            };

            Ok(saves::spark_sync::SparkSyncStatus {
                icloud_detected,
                detected_path,
                remote_save_count,
                local_save_count,
            })
        },
    )
    .await
    }
}

/// Saves the reader restored, which sync must treat as their latest choice.
#[cfg(target_os = "macos")]
fn restored_saves(
    game: &db::Game,
    app_data: Option<&Path>,
) -> Result<saves::spark_sync::Restored, String> {
    match app_data {
        Some(ad) if game.engine == "renpy" => saves::history::restored(game, ad),
        _ => Ok(Default::default()),
    }
}

#[tauri::command]
async fn sync_saves_with_spark(
    game_id: String,
    custom_path: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<saves::spark_sync::SparkSyncResult, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (game_id, custom_path, app, state);
        return Err("iCloud sync is currently only supported on macOS".into());
    }

    #[cfg(target_os = "macos")]
    {
    let _held = hold_title(&app_data(&app)?, &game_id).await?;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;
    let library = with_own_sync_folder(&state, &game)?;

    if game.engine != "renpy" {
        return Err("Only the saves of Ren’Py titles can be synced.".into());
    }
    saves::history::require_closed(&game)?;
    saves::check_save_folders(&game, &app_data(&app)?)?;
    capture_history(game.clone(), app_data(&app)?, "Before sync").await?;
    let app_data = app.path().app_data_dir().ok();
    let restored = restored_saves(&game, app_data.as_deref())?;
    let removed = saves::history::removed(&game, app_data.as_deref().ok_or("Missing application folder")?)?;
    let source = saves::spark_sync::sync_source_label(custom_path.as_deref());

    let (sync_res, remote_dir) = tokio::task::spawn_blocking(move || {
        let places = saves::places(&game, app_data.as_deref().ok_or("Missing application folder")?);
        let spark_root = saves::spark_sync::sync_root(custom_path)?
            .ok_or_else(|| {
                "Could not locate iCloud Drive Spark folder. Please specify a folder in Settings."
                    .to_string()
            })?;

        let remote_dir = saves::spark_sync::resolve_spark_game_saves_dir(&spark_root, &game.title, &library);
        let sync_result = saves::spark_sync::sync_title(&places.files, &places.dirs, &remote_dir, &restored, &removed);

        sync_result.map(|result| (result, remote_dir))
    })
    .await
    .map_err(|e| e.to_string())??;

    // Reconcile reading time from cloud saves into SQLite
    let _ = with_db(&state, |conn| {
        saves::spark_sync::sync_game_cloud_playtime(conn, &game_id, &remote_dir, source)
    });

    Ok(sync_res)
    }
}

#[tauri::command]
async fn reconcile_cloud_reading_time(
    custom_path: Option<String>,
    game_id: Option<String>,
    state: State<'_, AppState>,
) -> Result<saves::spark_sync::CloudReconcileResult, String> {
    let source = saves::spark_sync::sync_source_label(custom_path.as_deref());
    let Some(root) = saves::spark_sync::sync_root(custom_path)? else {
        return Ok(saves::spark_sync::CloudReconcileResult {
            games_updated: 0,
            total_seconds_synced: 0,
            sessions_created: 0,
            message: "No iCloud Spark directories detected on this system.".into(),
        });
    };

    with_db(&state, |conn| saves::spark_sync::reconcile_reading_time(conn, &root, game_id.as_deref(), source))
}

#[tauri::command]
async fn get_spark_slot_diffs(
    game_id: String,
    custom_path: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<saves::spark_sync::SparkSlotDiff>, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (game_id, custom_path, app, state);
        return Ok(Vec::new());
    }

    #[cfg(target_os = "macos")]
    {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;
    let library = with_own_sync_folder(&state, &game)?;

    let eng = engine_from_str(&game.engine);
    let app_data = app.path().app_data_dir().ok();

    tokio::task::spawn_blocking(move || {
        let core = cores::get(eng);
        let game_path = PathBuf::from(&game.path);
        let ctx = cores::SaveCtx {
            game_id: &game_id,
            game_path: &game_path,
            sandboxed: game.sandboxed,
            app_data: app_data.as_deref(),
        };

        let local_slots = core.list_slots(&ctx);
        let files = ctx.files_with(&core.save_dirs(&ctx));
        let restored = restored_saves(&game, app_data.as_deref())?;

        let spark_root = saves::spark_sync::sync_root(custom_path)?;

        let remote_dir = if let Some(root) = spark_root {
            saves::spark_sync::resolve_spark_game_saves_dir(&root, &game.title, &library)
        } else {
            return Ok(saves::spark_sync::diff_save_slots(&files, &local_slots, Path::new(""), &game_id, app_data.as_deref(), &restored));
        };

        Ok(saves::spark_sync::diff_save_slots(&files, &local_slots, &remote_dir, &game_id, app_data.as_deref(), &restored))
    })
    .await
    .map_err(|e| e.to_string())?
    }
}

#[tauri::command]
async fn resolve_spark_slot(
    game_id: String,
    slot_name: String,
    action: String,
    custom_path: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<String, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (game_id, slot_name, action, custom_path, app, state);
        return Err("iCloud sync is only supported on macOS".to_string());
    }

    #[cfg(target_os = "macos")]
    {
    let _held = hold_title(&app_data(&app)?, &game_id).await?;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;
    let library = with_own_sync_folder(&state, &game)?;

    saves::history::require_closed(&game)?;
    saves::check_save_folders(&game, &app_data(&app)?)?;
    capture_history(game.clone(), app_data(&app)?, "Before sync").await?;
    let app_data = app.path().app_data_dir().ok();

    tokio::task::spawn_blocking(move || {
        let ad = app_data.as_deref().ok_or("Missing application folder")?;
        let places = saves::places(&game, ad);

        let spark_root = saves::spark_sync::sync_root(custom_path)?
            .ok_or_else(|| "Could not locate iCloud Drive Spark folder".to_string())?;

        let remote_dir = saves::spark_sync::resolve_spark_game_saves_dir(&spark_root, &game.title, &library);

        if action == "keep_both" {
            return saves::history::keep_both(&game, ad, &remote_dir, &slot_name);
        }
        let made = !GameFiles::default().and(&spark_root).is_dir(&remote_dir);
        if slot_name == "persistent" {
            return Err("Gallery and endings stay on their original device.".into());
        }

        let (res, chosen) = saves::spark_sync::choose_version(
            &places.files.clone().and(&remote_dir), &places.dirs, &remote_dir, &slot_name, &action,
        )?;
        if game.engine == "renpy" {
            saves::history::note_restored(&game, ad, &chosen)?;
        }

        Ok(if made { format!("{res} {}", saves::spark_sync::new_folder_note(&remote_dir)) } else { res })
    })
    .await
    .map_err(|e| e.to_string())?
    }
}

#[tauri::command]
async fn scan_icloud_spark_games(
    custom_path: Option<String>,
    state: State<'_, AppState>,
) -> Result<Vec<saves::spark_sync::ICloudSparkGameCandidate>, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (state, custom_path);
        return Ok(Vec::new());
    }

    #[cfg(target_os = "macos")]
    {
    let games = with_db(&state, |conn| {
        db::get_all_games(conn).map_err(|e| e.to_string())
    })?;
    tokio::task::spawn_blocking(move || {
        let root = saves::spark_sync::sync_root(custom_path)?.ok_or("Spark folder unavailable")?;
        Ok(saves::spark_sync::scan_icloud_candidates(&games, &root))
    })
    .await
    .map_err(|e| e.to_string())?
    }
}

#[tauri::command]
async fn pull_icloud_spark_game(
    custom_path: Option<String>,
    folder_name: String,
    download_build: bool,
    download_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<saves::spark_sync::PullReport, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (custom_path, folder_name, download_build, download_id, app, state);
        return Err("iCloud sync is currently only supported on macOS".into());
    }

    #[cfg(target_os = "macos")]
    {
    let cancel = downloads::Cancel::new(download_id);
    let lib_dir = resolve_library_path(&app, &state, None)?;
    let ad = app_data(&app)?;
    let app_for_progress = app.clone();
    let folder_clone = folder_name.clone();

    let root = saves::spark_sync::sync_root(custom_path)?.ok_or("Spark folder unavailable")?;
    let existing_games = with_db(&state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))?;
    let linked = saves::spark_sync::find_library_match(&existing_games, &root, &folder_name);
    if let Some(game) = linked {
        saves::spark_sync::check_own_folder(game, &existing_games)?;
    }
    let saves::spark_sync::Pulled { game, download } = saves::spark_sync::pull_icloud_game_with_options(
        &root,
        &folder_name,
        &lib_dir,
        &ad,
        download_build.then_some(&cancel),
        linked,
        move |pct, msg| {
            let _ = app_for_progress.emit(
                "icloud-download-progress",
                saves::spark_sync::ICloudDownloadProgress::new(&folder_clone, saves::spark_sync::folder_to_title(&folder_clone), pct, msg),
            );
        },
    ).await?;

    let linked = linked.map(|game| game.id.as_str());
    let saved = with_db(&state, |conn| db::save_pulled_game(conn, linked, &game).map_err(|e| e.to_string()))?;
    let mut report = saves::spark_sync::PullReport::default();
    report.note_added(linked, &saved);
    report.add(game.title, Ok(download));

    let _ = app.emit("library-changed", ());
    Ok(report)
    }
}

#[tauri::command]
async fn pull_all_icloud_spark_games(
    custom_path: Option<String>,
    download_builds: Option<bool>,
    download_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<saves::spark_sync::PullReport, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (custom_path, download_builds, download_id, app, state);
        return Ok(Default::default());
    }

    #[cfg(target_os = "macos")]
    {
    let cancel = downloads::Cancel::new(download_id);
    let download_builds = download_builds.unwrap_or(true);
    let lib_dir = resolve_library_path(&app, &state, None)?;
    let ad = app_data(&app)?;
    let existing_games = with_db(&state, |conn| {
        db::get_all_games(conn).map_err(|e| e.to_string())
    })?;

    let root = saves::spark_sync::sync_root(custom_path)?.ok_or("Spark folder unavailable")?;
    let candidates = saves::spark_sync::scan_icloud_candidates(&existing_games, &root);
    let mut report = saves::spark_sync::PullReport::default();

    for candidate in candidates {
        if !saves::spark_sync::pulls_with_all(&candidate, download_builds) {
            continue;
        }
        if cancel.is_requested() {
            report.cancelled = true;
            break;
        }
        let app_for_progress = app.clone();
        let folder_clone = candidate.folder_name.clone();
        let linked = saves::spark_sync::find_library_match(&existing_games, &root, &candidate.folder_name);
        if let Some(Err(reason)) = linked.map(|game| saves::spark_sync::check_own_folder(game, &existing_games)) {
            report.add(candidate.title, Err(reason));
            continue;
        }

        let pulled = saves::spark_sync::pull_icloud_game_with_options(
            &root,
            &candidate.folder_name,
            &lib_dir,
            &ad,
            download_builds.then_some(&cancel),
            linked,
            move |pct, msg| {
                let _ = app_for_progress.emit(
                    "icloud-download-progress",
                    saves::spark_sync::ICloudDownloadProgress::new(&folder_clone, saves::spark_sync::folder_to_title(&folder_clone), pct, msg),
                );
            },
        ).await;
        if pulled.as_ref().is_err_and(|e| e == downloads::CANCELLED) {
            report.cancelled = true;
            break;
        }
        let linked = linked.map(|game| game.id.as_str());
        let saved = pulled.and_then(|pulled| {
            let saved = with_db(&state, |conn| db::save_pulled_game(conn, linked, &pulled.game).map_err(|e| e.to_string()))?;
            report.note_added(linked, &saved);
            Ok(pulled.download)
        });
        report.add(candidate.title, saved);
    }

    let _ = app.emit("library-changed", ());
    Ok(report)
    }
}

/// Which folder VNCove uses for the sync folder that the reader chose.
#[tauri::command]
async fn get_sync_folder(path: String) -> Result<saves::spark_sync::SyncFolder, String> {
    tokio::task::spawn_blocking(move || saves::spark_sync::chosen_folder(path)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn cancel_game_download(download_id: String) {
    downloads::cancel(download_id);
}

#[tauri::command]
async fn download_game_build(
    game_id: String,
    download_id: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    let cancel = downloads::Cancel::new(download_id);
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;

    let itch_url = game
        .itch_url
        .clone()
        .filter(|url| !url.is_empty())
        .ok_or("Add this title’s itch.io address first: edit its details and fill in itch.io URL.")?;
    let lib_dir = resolve_library_path(&app, &state, None)?;
    let ad = app_data(&app)?;
    let app_for_progress = app.clone();
    let title_clone = game.title.clone();

    let (dl_url, filename) = cancel.unless(saves::spark_sync::resolve_itch_direct_download(&itch_url)).await?;

    let extracted_root = saves::spark_sync::download_and_extract_game(
        &dl_url,
        &filename,
        &ad,
        &lib_dir,
        &cancel,
        move |pct, msg| {
            let _ = app_for_progress.emit(
                "icloud-download-progress",
                saves::spark_sync::ICloudDownloadProgress::new(&game_id, title_clone.clone(), pct, msg),
            );
        },
    ).await?;

    let _held = hold_title(&ad, &game.id).await?;
    // The reader may have changed or removed the title since, and its cover can arrive at any time.
    let now = || {
        with_db(&state, |conn| db::get_game(conn, &game.id).map_err(|e| e.to_string()))?
            .ok_or_else(|| "This title was removed during the download.".to_string())
    };
    let old_game = now()?;
    saves::carry_install_saves(Path::new(&old_game.path), &extracted_root, &Engine::RenPy, &ad, &old_game.id)?;
    let path = extracted_root.to_string_lossy().into_owned();
    saves::history::follow_update(&old_game, &Game { path: path.clone(), ..old_game.clone() }, &ad)?;
    let game = Game { path, missing_build: false, ..now()? };
    with_db(&state, |conn| db::update_game(conn, &game).map_err(|e| e.to_string()))?;

    let _ = app.emit("library-changed", ());
    Ok(game)
}

fn backup_save(
    game_id: String,
    save_path: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<saves::SaveSlot, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;

    let app_data = app_data(&app)?;
    let backup_dir = saves::game_backup_dir(&app_data, &game.id);
    saves::check_save_folders(&game, &app_data)?;
    let places = saves::places(&game, &app_data);
    let source = PathBuf::from(save_path);
    if !places.files.is_file(&source) || places.place_of(&source).is_none() {
        return Err("This save does not belong to the selected title.".into());
    }
    let dest = places.back_up(&source, &backup_dir)?;

    let meta = GameFiles::default().and(&backup_dir).metadata(&dest).map_err(|e| e.to_string())?;
    let modified = meta.modified().unwrap_or_else(|_| std::time::SystemTime::now());

    let info = saves::SaveInfo {
        name: dest
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "backup".into()),
        path: dest.to_string_lossy().to_string(),
        modified,
        size_bytes: meta.len(),
    };
    saves::saves_to_slots(&game_id, &[info], true)
        .into_iter()
        .next()
        .ok_or_else(|| "Failed to build backup save slot.".into())
}

fn restore_save(
    game_id: String,
    backup_path: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let ad = app_data(&app)?;
    let _held = title_lock::hold(&ad, &game_id)?;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;

    let backup_dir = saves::game_backup_dir(&ad, &game.id);
    let backup_path = PathBuf::from(backup_path);
    let is_backup = GameFiles::default().and(&backup_dir).is_file(&backup_path);
    if !is_backup || backup_path.parent().and_then(|dir| chosen::real(dir).ok()) != chosen::real(&backup_dir).ok() {
        return Err("This backup does not belong to the selected title.".into());
    }
    saves::restore_backup(&backup_path, &game, &ad)
}

#[tauri::command]
fn export_game_progress(
    game_id: String,
    dest_path: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<usize, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;
    let ad = app_data(&app)?;
    saves::export_game_progress(
        &ad,
        &game.id,
        &game.title,
        &game.engine,
        game.sandboxed,
        &saves::places(&game, &ad),
        &PathBuf::from(dest_path),
    )
}

#[tauri::command(async)]
fn import_game_progress(
    game_id: String,
    source_path: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let ad = app_data(&app)?;
    let _held = title_lock::hold(&ad, &game_id)?;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", game_id))
    })?;
    saves::import_game_progress(&ad, &game.id, &game.title, &game.engine, game.sandboxed, &PathBuf::from(source_path))
}

#[tauri::command]
fn get_library_path(app: AppHandle, state: State<AppState>) -> Result<Option<String>, String> {
    resolve_library_path(&app, &state, None).map(|path| Some(path.to_string_lossy().into_owned()))
}

#[tauri::command]
fn set_library_path(path: String, state: State<AppState>) -> Result<(), String> {
    with_db(&state, |conn| {
        db::set_setting(conn, "library_path", &path).map_err(|e| e.to_string())
    })
}

/// True when `path` is one of the granted locations or inside a granted folder, after
/// resolving `..` and links.
fn path_is_granted(path: &Path, grants: &[(PathBuf, bool)]) -> bool {
    let Ok(path) = chosen::real(path) else { return false };
    grants.iter().any(|(root, recursive)| {
        chosen::real(root).is_ok_and(|root| path == root || (*recursive && path.starts_with(&root)))
    })
}

/// Show a file or folder in Finder, Explorer or the Linux file manager, if it belongs to
/// VNCove: app data, the library folder, a title's folder or its cover.
fn show_in_file_manager(path: &str, app: &AppHandle, state: &State<'_, AppState>) -> Result<(), String> {
    let p = PathBuf::from(path);
    let library = resolve_library_path(app, state, None)?;
    if p == library {
        chosen::create_dir_all(&library).map_err(|e| format!("Couldn’t create the library folder: {e}"))?;
    }
    if !chosen::exists(&p) {
        return Err(format!("Path does not exist: {path}"));
    }
    let mut grants = vec![(app_data(app)?, true), (library, true)];
    for game in with_db(state, |conn| db::get_all_games(conn).map_err(|e| e.to_string()))? {
        grants.extend(game_asset_grants(&game.path, game.cover_image.as_deref()));
    }
    if !path_is_granted(&p, &grants) {
        return Err("VNCove can only show files in your library, your titles’ folders or its own data.".into());
    }
    file_manager_command(&p)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open folder: {e}"))
}

fn file_manager_command(p: &Path) -> std::process::Command {
    #[cfg(target_os = "macos")]
    {
        let mut cmd = crate::tool::tool("open");
        // `open` would launch an app or other bundle, so select those in their folder instead.
        // Version suffixes such as `Title-1.0` are ordinary folders.
        let bundle = p
            .extension()
            .is_some_and(|e| e.to_string_lossy().chars().all(|c| c.is_ascii_alphabetic()));
        if chosen::is_file(p) || bundle {
            cmd.arg("-R");
        }
        cmd.arg(p);
        cmd
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = crate::tool::tool("explorer");
        if chosen::is_file(p) {
            cmd.arg(format!("/select,{}", p.display()));
        } else {
            cmd.arg(p);
        }
        cmd
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let mut cmd = crate::tool::tool("xdg-open");
        cmd.arg(if chosen::is_file(p) { p.parent().unwrap_or(p) } else { p });
        cmd
    }
}

#[tauri::command]
fn open_path_in_file_manager(path: String, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    show_in_file_manager(&path, &app, &state)
}

#[tauri::command]
fn list_renpy_sdks(app: AppHandle) -> Result<Vec<renpy_sdk::RenpySdk>, String> {
    let ad = app_data(&app)?;
    Ok(renpy_sdk::list_sdks(&ad))
}

/// Which version of Ren'Py a title was made with, and which registered SDK suits it.
#[tauri::command(async)]
fn suited_renpy_sdk(game_id: String, app: AppHandle, state: State<AppState>) -> Result<launch_plan::SuitedRuntime, String> {
    let game = with_db(&state, |conn| db::get_game(conn, &game_id).map_err(|e| e.to_string()))?
        .ok_or_else(|| format!("Game not found: {game_id}"))?;
    Ok(launch_plan::suited_runtime(&game, &app_data(&app)?))
}

#[tauri::command]
fn list_renpy_sdk_catalog(app: AppHandle) -> Result<Vec<renpy_sdk::SdkCatalogEntry>, String> {
    let ad = app_data(&app)?;
    Ok(renpy_sdk::catalog_entries(&ad))
}

/// Download a curated SDK (blocking work offloaded to blocking pool).
#[tauri::command]
async fn download_renpy_sdk(
    version: String,
    app: AppHandle,
) -> Result<renpy_sdk::RenpySdk, String> {
    let ad = app_data(&app)?;
    let app2 = app.clone();
    let version = version.trim().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        renpy_sdk::download_sdk(|progress| { let _ = app2.emit("sdk-download-progress", &progress); }, &ad, &version)
    })
    .await
    .map_err(|e| format!("Download task failed: {e}"))?
}

#[tauri::command]
fn register_renpy_sdk(path: String, app: AppHandle) -> Result<renpy_sdk::RenpySdk, String> {
    let ad = app_data(&app)?;
    renpy_sdk::register_sdk(&ad, Path::new(&path))
}

#[tauri::command]
fn remove_renpy_sdk(sdk_id: String, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    let ad = app_data(&app)?;
    let sdk_path = renpy_sdk::sdks_root(&ad).join(&sdk_id);
    with_db(&state, |conn| {
        let pinned = db::get_all_games(conn).map_err(|e| e.to_string())?.into_iter()
            .filter(|game| game.pinned_runtime.as_deref().is_some_and(|p| Path::new(p).starts_with(&sdk_path)))
            .map(|game| game.title).collect::<Vec<_>>();
        if !pinned.is_empty() {
            return Err(format!("Before removing this SDK, open the game’s page and choose another version under Game settings → Options → Ren’Py version to run it with. Used by {}.", pinned.join(", ")));
        }
        renpy_sdk::remove_sdk(&ad, &sdk_id)
    })
}

#[tauri::command]
async fn check_game_updates(
    game_id: String,
    state: State<'_, AppState>,
) -> Result<updates::UpdateCheckResult, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;

    check_title_update(&game, &state)
        .await?
        .ok_or_else(|| "Add a source link with version checking enabled under Game settings on the game’s page.".into())
}

async fn check_title_update(
    game: &Game,
    state: &State<'_, AppState>,
) -> Result<Option<updates::UpdateCheckResult>, String> {
    let link = with_db(state, |conn| {
        if game.itch_url.is_some()
            && db::list_links_for_game(conn, &game.id)
                .map_err(|e| e.to_string())?
                .is_empty()
        {
            db::sync_legacy_urls_to_links(conn, game).map_err(|e| e.to_string())?;
        }
        db::primary_check_link(conn, &game.id).map_err(|e| e.to_string())
    })?;

    let mut result = if let Some(ref link) = link {
        updates::check_link(
            &game.id,
            &link.url,
            &link.provider,
            &link.check_mode,
            link.extra_json.as_deref(),
            game.version.as_deref(),
        )
        .await?
    } else {
        return Ok(None);
    };

    let now = Utc::now().to_rfc3339();
    with_db(state, |conn| {
        let current = db::get_game(conn, &game.id).map_err(|e| e.to_string())?;
        if !current.is_some_and(|g| g.path == game.path && g.version == game.version) {
            return Err("The installation changed during the check. Check again.".into());
        }
        db::set_last_update_check_at(conn, &game.id, &now).map_err(|e| e.to_string())?;
        if result.has_update {
            result.skipped = db::is_update_skipped(conn, &game.id, result.remote_version.as_deref())
                .map_err(|e| e.to_string())?;
        }
        if result.has_update {
            db::upsert_pending_update(
                conn,
                &game.id,
                result.remote_version.as_deref(),
                Some(&result.message),
                Some(&result.source),
                result.remote_url.as_deref(),
                &now,
            )
            .map_err(|e| e.to_string())?;
        } else if result.remote_version.is_some() && result.current_version.is_some() {
            db::resolve_pending_updates(conn, &game.id).map_err(|e| e.to_string())?;
        }
        Ok::<(), String>(())
    })?;
    Ok(Some(result))
}

#[derive(Debug, Serialize, Deserialize)]
struct BatchUpdateCheckResult {
    checked: u32,
    found: u32,
    errors: u32,
    failures: Vec<(String, String)>,
    results: Vec<updates::UpdateCheckResult>,
}

#[tauri::command]
async fn check_all_game_updates(
    on_progress: tauri::ipc::Channel<(usize, usize, String)>,
    state: State<'_, AppState>,
) -> Result<BatchUpdateCheckResult, String> {
    let games = with_db(&state, |conn| {
        db::get_all_games(conn).map_err(|e| e.to_string())
    })?;

    let mut checked = 0u32;
    let mut found = 0u32;
    let mut failures = Vec::new();
    let mut results = Vec::new();

    for (index, game) in games.iter().enumerate() {
        let _ = on_progress.send((index, games.len(), game.title.clone()));
        match check_title_update(game, &state).await {
            Ok(None) => continue,
            Ok(Some(result)) => {
                if result.has_update && !result.skipped {
                    found += 1;
                }
                results.push(result);
            }
            Err(message) => failures.push((game.id.clone(), message)),
        }
        checked += 1;
    }

    Ok(BatchUpdateCheckResult {
        checked,
        found,
        errors: failures.len() as u32,
        failures,
        results,
    })
}

#[tauri::command]
fn get_pending_updates(state: State<AppState>) -> Result<Vec<db::DetectedUpdate>, String> {
    with_db(&state, |conn| {
        db::list_pending_updates(conn).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn get_game_updates(
    game_id: String,
    state: State<AppState>,
) -> Result<Vec<db::DetectedUpdate>, String> {
    with_db(&state, |conn| {
        db::list_updates_for_game(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn dismiss_game_update(game_id: String, state: State<AppState>) -> Result<(), String> {
    with_db(&state, |conn| {
        db::dismiss_pending_updates(conn, &game_id, &Utc::now().to_rfc3339())
            .map_err(|e| e.to_string())
    })
}

#[derive(Debug, Deserialize)]
struct AddGameLinkRequest {
    game_id: String,
    url: String,
    label: Option<String>,
    role: Option<String>,
    check_mode: Option<String>,
    provider: Option<String>,
    extra_json: Option<String>,
    is_primary_update: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct UpdateGameLinkRequest {
    id: String,
    game_id: String,
    url: String,
    label: Option<String>,
    role: Option<String>,
    check_mode: Option<String>,
    provider: Option<String>,
    extra_json: Option<String>,
    is_primary_update: Option<bool>,
}

#[tauri::command]
fn list_game_links(
    game_id: String,
    state: State<AppState>,
) -> Result<Vec<db::GameLink>, String> {
    with_db(&state, |conn| {
        // Backfill once if classic columns exist and links empty.
        if let Ok(Some(g)) = db::get_game(conn, &game_id) {
            let links = db::list_links_for_game(conn, &game_id).map_err(|e| e.to_string())?;
            if links.is_empty() {
                let _ = db::sync_legacy_urls_to_links(conn, &g);
            }
        }
        db::list_links_for_game(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn add_game_link(
    request: AddGameLinkRequest,
    state: State<AppState>,
) -> Result<db::GameLink, String> {
    let url = request.url.trim().to_string();
    if url.is_empty() {
        return Err("URL is required".into());
    }
    let provider = request
        .provider
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| db::infer_link_provider(&url).to_string());
    let check_mode = request
        .check_mode
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| db::default_check_mode_for_provider(&provider).to_string());
    let role = request
        .role
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "release".into());
    let existing = with_db(&state, |conn| {
        db::list_links_for_game(conn, &request.game_id).map_err(|e| e.to_string())
    })?;
    let is_primary = request
        .is_primary_update
        .unwrap_or_else(|| {
            check_mode != "none"
                && !existing.iter().any(|l| l.is_primary_update && l.check_mode != "none")
        });

    let link = db::GameLink {
        id: Uuid::new_v4().to_string(),
        game_id: request.game_id,
        provider,
        url,
        label: request.label.filter(|s| !s.trim().is_empty()),
        role,
        check_mode,
        extra_json: request.extra_json.filter(|s| !s.trim().is_empty()),
        is_primary_update: is_primary,
    };
    with_db(&state, |conn| {
        db::add_game_link(conn, &link).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn update_game_link(
    request: UpdateGameLinkRequest,
    state: State<AppState>,
) -> Result<db::GameLink, String> {
    let url = request.url.trim().to_string();
    if url.is_empty() {
        return Err("URL is required".into());
    }
    let provider = request
        .provider
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| db::infer_link_provider(&url).to_string());
    let check_mode = request
        .check_mode
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| db::default_check_mode_for_provider(&provider).to_string());
    let link = db::GameLink {
        id: request.id,
        game_id: request.game_id,
        provider,
        url,
        label: request.label.filter(|s| !s.trim().is_empty()),
        role: request
            .role
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "release".into()),
        check_mode,
        extra_json: request.extra_json.filter(|s| !s.trim().is_empty()),
        is_primary_update: request.is_primary_update.unwrap_or(false),
    };
    with_db(&state, |conn| {
        db::update_game_link(conn, &link).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn delete_game_link(link_id: String, state: State<AppState>) -> Result<(), String> {
    with_db(&state, |conn| {
        db::delete_game_link(conn, &link_id).map_err(|e| e.to_string())
    })
}

/// Auto-extract on import/update when the game option is set and the core supports art.
fn maybe_auto_extract_art(game: &Game, ad: &Path) {
    if !game.auto_extract_art {
        return;
    }
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().art_gallery {
        return;
    }
    let ctx = cores::ArtCtx {
        game_path: Path::new(&game.path),
        app_data: ad,
        game_id: &game.id,
        max_files: 6000,
    };
    let _ = core.extract_art(&ctx);
}

fn run_music_extract(game: &Game, ad: &Path, include_voice: bool) -> Result<Vec<music::TrackItem>, String> {
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().music_extractor {
        return Err("Music extraction is not supported for this engine.".into());
    }
    let ctx = cores::MusicCtx {
        game_path: Path::new(&game.path),
        app_data: ad,
        game_id: &game.id,
        max_files: 1500,
        include_voice,
    };
    core.extract_music(&ctx)
}

/// Auto-extract on import/update when the game option is set. Runs detached so a large
/// soundtrack never holds up the import itself.
fn maybe_auto_extract_music(game: &Game, ad: &Path) {
    if !game.auto_extract_music {
        return;
    }
    if !cores::get(engine_from_str(&game.engine)).capabilities().music_extractor {
        return;
    }
    let (game, ad) = (game.clone(), ad.to_path_buf());
    tauri::async_runtime::spawn_blocking(move || {
        // Keep whatever the reader chose last time (voice clips included or not).
        let had_voice = music::list_music(&ad, &game.id)
            .map(|t| t.iter().any(|x| x.category == "voice"))
            .unwrap_or(false);
        if let Err(e) = run_music_extract(&game, &ad, had_voice) {
            eprintln!("Auto music extraction failed for {}: {}", game.title, e);
        }
    });
}

#[tauri::command]
async fn extract_game_music(
    game_id: String,
    include_voice: Option<bool>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<music::TrackItem>, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let ad = app_data(&app)?;
    // Archive decoding can take a while; keep it off the main thread.
    tokio::task::spawn_blocking(move || run_music_extract(&game, &ad, include_voice.unwrap_or(false)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn list_game_music(game_id: String, app: AppHandle) -> Result<Vec<music::TrackItem>, String> {
    let ad = app_data(&app)?;
    tokio::task::spawn_blocking(move || music::list_music(&ad, &game_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_game_music_folder(game_id: String, app: AppHandle) -> Result<(), String> {
    let dir = music::music_dir(&app_data(&app)?, &game_id);
    if !chosen::is_dir(&dir) {
        return Err("No music has been extracted for this title yet.".into());
    }
    file_manager_command(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to open folder: {e}"))
}

/// Delete a game's extracted music to free disk space (the game's own files are untouched).
#[tauri::command]
fn clear_game_music(game_id: String, app: AppHandle) -> Result<(), String> {
    music::purge_music(&app_data(&app)?, &game_id);
    Ok(())
}

fn gallery_cast_members(conn: &rusqlite::Connection, game_id: &str) -> Vec<art::ArtCastMember> {
    db::list_game_characters(conn, game_id)
        .unwrap_or_default()
        .into_iter()
        .map(|c| art::ArtCastMember {
            id: c.id,
            name: c.name,
            aliases: c.aliases,
            notes: c.notes,
        })
        .collect()
}

fn gallery_to_db_items(
    conn: &rusqlite::Connection,
    game_id: &str,
    images: Vec<art::GalleryImage>,
) -> Vec<db::GameArtItem> {
    let cast: Vec<art::PreparedCastMember> = gallery_cast_members(conn, game_id)
        .iter()
        .map(art::PreparedCastMember::from_member)
        .collect();
    let now = chrono::Utc::now().to_rfc3339();

    images
        .into_iter()
        .map(|img| {
            let rel = if img.folder.is_empty() {
                img.name.clone()
            } else {
                format!("{}/{}", img.folder, img.name)
            };
            let id = format!("{}_{}", game_id, Uuid::new_v4());
            let p = Path::new(&img.path);
            let (w, h) = art::inspect_image_dimensions(p);
            let size = art::inspect_file_size(p);
            let spoiler = art::classify_spoiler_level(&rel, &img.category);

            // Folder-code + name/alias/var matching for sprites / CGs / events.
            // Room plates (`BG.png`) and UI chrome stay unattached.
            let (matched_char_id, matched_char_name) =
                match art::match_art_character_prepared(&rel, &img.category, &cast) {
                    Some((id, name)) => (Some(id), Some(name)),
                    None => (None, None),
                };

            db::GameArtItem {
                id,
                game_id: game_id.to_string(),
                file_path: img.path.clone(),
                path: img.path,
                file_name: img.name.clone(),
                name: img.name,
                folder: img.folder,
                category: img.category,
                character_id: matched_char_id,
                character_name: matched_char_name,
                spoiler_level: spoiler,
                is_favorite: false,
                is_unlocked: true,
                width: w,
                height: h,
                file_size_bytes: size,
                palette_json: None,
                user_notes: None,
                source: "local".into(),
                created_at: now.clone(),
            }
        })
        .collect()
}

#[tauri::command]
fn extract_game_art(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<Vec<db::GameArtItem>, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().art_gallery {
        return Err("Art gallery is not supported for this engine.".into());
    }
    let ad = app_data(&app)?;
    let ctx = cores::ArtCtx {
        game_path: Path::new(&game.path),
        app_data: &ad,
        game_id: &game.id,
        max_files: 6000,
    };
    let raw_images = core.extract_art(&ctx)?;

    with_db(&state, |conn| {
        let db_items = gallery_to_db_items(conn, &game_id, raw_images);
        db::save_game_art(conn, &game_id, &db_items).map_err(|e| e.to_string())?;
        let _ = db::mark_art_classify_current(conn, &game_id);
        db::list_game_art(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn list_game_art(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<Vec<db::GameArtItem>, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().art_gallery {
        return Ok(vec![]);
    }

    // Refresh categories/cast links only when heuristics changed — not on every open.
    let existing = with_db(&state, |conn| {
        let _ = db::reclassify_game_art_if_stale(conn, &game_id);
        db::list_game_art(conn, &game_id).map_err(|e| e.to_string())
    })?;

    if !existing.is_empty() {
        return Ok(existing);
    }

    // Auto-migrate on first list if gallery exists on disk
    let ad = app_data(&app)?;
    let ctx = cores::ArtCtx {
        game_path: Path::new(&game.path),
        app_data: &ad,
        game_id: &game.id,
        max_files: 6000,
    };
    let disk_images = core.list_art(&ctx).unwrap_or_default();
    if disk_images.is_empty() {
        return Ok(vec![]);
    }

    with_db(&state, |conn| {
        let db_items = gallery_to_db_items(conn, &game_id, disk_images);
        let _ = db::save_game_art(conn, &game_id, &db_items);
        let _ = db::mark_art_classify_current(conn, &game_id);
        db::list_game_art(conn, &game_id).map_err(|e| e.to_string())
    })
}

#[tauri::command]
async fn art_duplicate_groups(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<Vec<String>>, String> {
    let paths = with_db(&state, |conn| {
        db::list_game_art(conn, &game_id)
            .map(|items| items.into_iter().map(|item| item.file_path).collect())
            .map_err(|e| e.to_string())
    })?;
    let root = art::gallery_dir(&app_data(&app)?, &game_id);
    tokio::task::spawn_blocking(move || art::duplicates::find(&root, paths))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_art_favorite(
    art_id: String,
    favorite: bool,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::toggle_art_favorite(conn, &art_id, favorite).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn update_art_notes(
    art_id: String,
    notes: Option<String>,
    state: State<AppState>,
) -> Result<(), String> {
    with_db(&state, |conn| {
        db::update_art_user_notes(conn, &art_id, notes.as_deref()).map_err(|e| e.to_string())
    })
}

#[tauri::command]
fn set_art_as_game_cover(
    game_id: String,
    art_id: String,
    state: State<AppState>,
) -> Result<String, String> {
    with_db(&state, |conn| {
        let art_items = db::list_game_art(conn, &game_id).map_err(|e| e.to_string())?;
        let target = art_items
            .into_iter()
            .find(|a| a.id == art_id)
            .ok_or_else(|| format!("Art item not found: {art_id}"))?;

        let mut fields = serde_json::Map::new();
        fields.insert("cover_image".into(), serde_json::Value::String(target.file_path.clone()));
        let update = db::UpdateGame {
            id: game_id.clone(),
            fields,
        };
        db::apply_game_update(conn, &update).map_err(|e| e.to_string())?;
        Ok(target.file_path)
    })
}

#[tauri::command]
fn reveal_art_in_file_manager(file_path: String, app: AppHandle, state: State<AppState>) -> Result<(), String> {
    show_in_file_manager(&file_path, &app, &state)
}

// ---------------------------------------------------------------------------
// Translate commands (Phase C)
// ---------------------------------------------------------------------------

#[tauri::command]
async fn extract_text_units(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<cores::TextUnit>, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core_id = eng; // Engine is Copy? check
    let game_path = PathBuf::from(&game.path);
    let ad = app_data(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        let core = cores::get(core_id);
        if !core.capabilities().translate_batch {
            return Err("Translation is not supported for this engine.".into());
        }
        let project_root = core.project_root(&game_path)?;
        let empty: Vec<(String, String)> = vec![];
        let ctx = cores::TranslateCtx {
            game_path: &game_path,
            project_root: &project_root,
            target_lang: "",
            app_data: &ad,
            translated_units: &empty,
        };
        core.extract_text_units(&ctx)
    })
    .await
    .map_err(|e| format!("Extract task failed: {e}"))?
}

#[derive(Debug, Deserialize)]
pub struct ApplyTranslationRequest {
    pub game_id: String,
    pub lang: String,
    pub units: Vec<(String, String)>, // (source_text, translated_text)
}

#[tauri::command(async)]
fn apply_translation(
    request: ApplyTranslationRequest,
    app: AppHandle,
    state: State<AppState>,
) -> Result<cores::TranslateSnapshot, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &request.game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {}", request.game_id))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().translate_batch {
        return Err("Translation is not supported for this engine.".into());
    }
    let game_path = PathBuf::from(&game.path);
    let project_root = core.project_root(&game_path)?;
    let ad = app_data(&app)?;
    let ctx = cores::TranslateCtx {
        game_path: &game_path,
        project_root: &project_root,
        target_lang: &request.lang,
        app_data: &ad,
        translated_units: &request.units,
    };
    security::approval::Title::new(&game, &ad).edit(|| core.apply_translation(&ctx))
}

#[tauri::command(async)]
fn disable_translation(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    let game_path = PathBuf::from(&game.path);
    let project_root = core.project_root(&game_path)?;
    let ad = app_data(&app)?;
    let empty: Vec<(String, String)> = vec![];
    let ctx = cores::TranslateCtx {
        game_path: &game_path,
        project_root: &project_root,
        target_lang: "",
        app_data: &ad,
        translated_units: &empty,
    };
    security::approval::Title::new(&game, &ad).edit(|| core.disable_translation(&ctx))
}

#[tauri::command(async)]
fn re_enable_translation(
    game_id: String,
    lang: Option<String>,
    app: AppHandle,
    state: State<AppState>,
) -> Result<cores::TranslateSnapshot, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().translate_batch {
        return Err("Translation is not supported for this engine.".into());
    }
    security::approval::Title::new(&game, &app_data(&app)?)
        .edit(|| core.re_enable_translation(Path::new(&game.path), lang.as_deref()))
}

#[derive(Debug, Serialize)]
struct ReadingToolsStatus {
    fonts_active: bool,
    translation_active: bool,
    translation_lang: Option<String>,
    translation_lines: u32,
    translation_has_pack: bool,
    detected_engine_version: Option<String>,
    project_root: Option<String>,
}

#[tauri::command]
fn read_string_map_file(path: String) -> Result<std::collections::HashMap<String, String>, String> {
    let raw = chosen::read_to_string(Path::new(&path)).map_err(|e| format!("Couldn’t read file: {e}"))?;
    let map: std::collections::HashMap<String, String> =
        serde_json::from_str(&raw).map_err(|e| format!("JSON must be an object of strings: {e}"))?;
    if map.is_empty() {
        return Err("Map is empty.".into());
    }
    Ok(map)
}

#[tauri::command]
fn get_reading_tools_status(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<ReadingToolsStatus, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    let caps = core.capabilities();
    let game_path = PathBuf::from(&game.path);
    let project_root = core.project_root(&game_path).ok();
    let _ = app_data(&app)?;

    let (fonts_active, translation_active, translation_lang, translation_lines, translation_has_pack, version) =
        if let Some(ref root) = project_root {
            let fonts = if caps.fonts_layer {
                core.fonts_layer_active(&game_path)
            } else {
                false
            };
            let tl = if caps.translate_batch {
                core.translation_layer_status(&game_path)
            } else {
                cores::TranslationLayerStatus::inactive()
            };
            let ver = if game.engine == "renpy" {
                cores::renpy::discover_sdk_version(&game_path)
            } else {
                core.discover_version(root)
                    .or_else(|| core.discover_version(&game_path))
            };
            (
                fonts,
                tl.active,
                tl.lang,
                tl.lines_mapped,
                tl.has_pack,
                ver,
            )
        } else {
            (
                false,
                false,
                None,
                0,
                false,
                core.discover_version(&game_path),
            )
        };

    Ok(ReadingToolsStatus {
        fonts_active,
        translation_active,
        translation_lang,
        translation_lines,
        translation_has_pack,
        detected_engine_version: version,
        project_root: project_root.map(|p| p.to_string_lossy().into_owned()),
    })
}

#[derive(Debug, Deserialize)]
pub struct AppleTranslateBatchRequest {
    pub job_id: String,
    pub source: String,
    pub target: String,
    pub texts: Vec<String>,
}

#[tauri::command]
fn apple_translate_available(app: AppHandle) -> bool {
    match app_data(&app) {
        Ok(ad) => services::apple_translate::apple_translate_available(&ad),
        Err(_) => false,
    }
}

#[tauri::command]
fn cancel_apple_translate(job_id: String) {
    services::apple_translate::cancel(&job_id);
}

/// Batch translate with on-device Apple Translate. Runs off the UI thread.
/// Emits `translate-progress` events.
#[tauri::command]
async fn run_apple_translate_batch(
    request: AppleTranslateBatchRequest,
    app: AppHandle,
) -> Result<Vec<String>, String> {
    let ad = app_data(&app)?;
    let app2 = app.clone();
    let job = services::apple_translate::TranslationJob::register(request.job_id)?;
    let source = request.source;
    let target = request.target;
    let texts = request.texts;
    // Sync commands run on the AppKit/main thread and beachball; keep work off-main.
    tauri::async_runtime::spawn_blocking(move || {
        services::apple_translate::translate_batch(&app2, &ad, &source, &target, &texts, job)
    })
    .await
    .map_err(|e| format!("Translate task failed: {e}"))?
}

// ---------------------------------------------------------------------------
// Font commands (Phase F)
// ---------------------------------------------------------------------------

#[tauri::command(async)]
fn apply_fonts(
    game_id: String,
    font_paths: Vec<String>,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().fonts_layer {
        return Err("Font injection is not supported for this engine.".into());
    }
    let game_path = PathBuf::from(&game.path);
    let project_root = core.project_root(&game_path)?;
    let ad = app_data(&app)?;
    let paths: Vec<PathBuf> = font_paths.iter().map(PathBuf::from).collect();
    let ctx = cores::FontCtx {
        game_path: &game_path,
        project_root: &project_root,
        font_paths: &paths,
        app_data: &ad,
    };
    security::approval::Title::new(&game, &ad).edit(|| core.apply_fonts(&ctx))
}

#[tauri::command(async)]
fn apply_font_preset(
    game_id: String,
    preset: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    if !core.capabilities().fonts_layer {
        return Err("Font injection is not supported for this engine.".into());
    }
    if preset == "dyslexic" {
        return security::approval::Title::new(&game, &app_data(&app)?)
            .edit(|| crate::cores::renpy::fonts::apply_dyslexic(Path::new(&game.path)));
    }

    let font_path = crate::cores::renpy::fonts::get_preset_path(&preset)
        .ok_or_else(|| format!("Font preset '{preset}' is not available on this platform."))?;
    apply_fonts(
        game_id,
        vec![font_path.to_string_lossy().to_string()],
        app,
        state,
    )
}

#[tauri::command(async)]
fn disable_fonts(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let eng = engine_from_str(&game.engine);
    let core = cores::get(eng);
    let game_path = PathBuf::from(&game.path);
    let project_root = core.project_root(&game_path)?;
    let ad = app_data(&app)?;
    let empty: Vec<PathBuf> = vec![];
    let ctx = cores::FontCtx {
        game_path: &game_path,
        project_root: &project_root,
        font_paths: &empty,
        app_data: &ad,
    };
    security::approval::Title::new(&game, &ad).edit(|| core.disable_fonts(&ctx))
}

#[derive(Serialize)]
struct SandboxInfo {
    sandboxed: bool,
    path: Option<String>,
    size_bytes: u64,
    block_network: bool,
}

#[tauri::command]
fn get_sandbox_info(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<SandboxInfo, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let ad = app_data(&app)?;
    let path = if game.sandboxed {
        Some(
            sandbox::sandbox_root(&ad, &game.id)
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        None
    };
    let size_bytes = if game.sandboxed {
        sandbox::sandbox_size_bytes(&ad, &game.id)
    } else {
        0
    };
    Ok(SandboxInfo {
        sandboxed: game.sandboxed,
        path,
        size_bytes,
        block_network: game.block_network,
    })
}

/// What is enforced for this title on this system, or why it can't be opened.
#[tauri::command]
async fn get_launch_protection(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<containment::status::Protection, String> {
    let game = history_game(&state, &game_id)?;
    let ad = app_data(&app)?;
    let library = resolve_library_path(&app, &state, None)?;
    tokio::task::spawn_blocking(move || containment::status::protection(&game, &ad, Some(&library)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn audit_game_security(
    game_id: String,
    state: State<AppState>,
) -> Result<security::SecurityReport, String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let path = PathBuf::from(&game.path);
    Ok(security::audit_game_folder(&path, Some(&game.engine)))
}

fn toggle_game_sandbox(
    game_id: String,
    enabled: bool,
    app: AppHandle,
    state: State<AppState>,
) -> Result<Game, String> {
    let ad = app_data(&app)?;
    let _held = title_lock::hold(&ad, &game_id)?;
    title_lock::require_closed(&ad, &game_id)?;
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;

    if game.sandboxed == enabled {
        return Ok(game);
    }
    move_saves_for_sandbox(&ad, &game, enabled)?;
    with_db(&state, |conn| note_sandbox(conn, &game.id, enabled))
}

/// Take a title's saves into its sandbox or out of it. The caller holds the title.
fn move_saves_for_sandbox(ad: &Path, game: &Game, enabled: bool) -> Result<(), String> {
    saves::history::require_closed(game)?;
    if enabled {
        sandbox::ensure_sandbox_dirs(ad, &game.id)?;
    }
    saves::history::protect(game, ad, "Before changing save locations")?;
    saves::migrate_sandbox_toggle(ad, game, enabled)?;
    if !enabled {
        private_copy::note_played_outside(ad, &game.id)?;
    }
    Ok(())
}

/// The other half of `move_saves_for_sandbox`.
fn note_sandbox(conn: &rusqlite::Connection, id: &str, enabled: bool) -> Result<Game, String> {
    let mut fields = serde_json::Map::new();
    fields.insert("sandboxed".into(), serde_json::Value::Bool(enabled));
    // The reader has just moved the saves themselves.
    sandbox::note_left_behind(conn, id, None)?;
    db::apply_game_update(conn, &UpdateGame { id: id.into(), fields })
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "Failed to update game sandbox state".into())
}

/// The private copy of a title that changes its own files. Nothing for any other title.
#[tauri::command]
async fn get_private_copy(
    game_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<private_copy::Info>, String> {
    let (game, ad) = (history_game(&state, &game_id)?, app_data(&app)?);
    tokio::task::spawn_blocking(move || private_copy::info(&game, &ad)).await.map_err(|e| e.to_string())
}

/// `anyway` is the reader's yes to losing what History can't keep; see `private_copy::TOO_MUCH_TO_KEEP`.
#[tauri::command]
async fn reset_private_copy(game_id: String, anyway: Option<bool>, app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let ad = app_data(&app)?;
    let _held = hold_title(&ad, &game_id).await?;
    let game = history_game(&state, &game_id)?;
    let reset = move || {
        saves::history::require_closed(&game)?;
        private_copy::reset(&game, &ad, anyway == Some(true))
    };
    tokio::task::spawn_blocking(reset).await.map_err(|e| e.to_string())?
}

#[tauri::command]
fn reveal_sandbox_folder(
    game_id: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let game = with_db(&state, |conn| {
        db::get_game(conn, &game_id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("Game not found: {game_id}"))
    })?;
    let ad = app_data(&app)?;
    let sb_path = sandbox::ensure_sandbox_dirs(&ad, &game.id)?;

    #[cfg(target_os = "macos")]
    {
        let _ = crate::tool::tool("open").arg(&sb_path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = crate::tool::tool("explorer.exe").arg(&sb_path).spawn();
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = crate::tool::tool("xdg-open").arg(&sb_path).spawn();
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(AppState {
            db: Mutex::new(None),
        })
        .setup(|app| {
            let app_data_dir = app
                .path()
                .app_data_dir()
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            chosen::create_dir_all(&app_data_dir)?;
            let data = app_data_dir.clone();
            std::thread::spawn(move || downloads::clear_leftovers(&data));
            telemetry::start(&app_data_dir);
            let conn = db::init_db(&app_data_dir)
                .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            if let Err(e) = sandbox::contain_existing_titles(&conn, &app_data_dir) {
                eprintln!("Couldn't turn the sandbox on for existing titles: {e}");
            }
            // Clear pending update badges that can't be real peers of the install.
            let _ = db::reconcile_noisy_pending(&conn);

            let state = app.state::<AppState>();
            let mut db_guard = state
                .db
                .lock()
                .map_err(|_| "Failed to acquire database mutex")?;
            if let Ok(games) = db::get_all_games(&conn) {
                allow_game_assets(app.handle(), &games);
                for game in &games {
                    private_copy::note_folder(game, &app_data_dir);
                }
            }
            *db_guard = Some(conn);

            #[cfg(target_os = "macos")]
            {
                use tauri::menu::{Menu, MenuItem, PredefinedMenuItem, Submenu};
                let handle = app.handle();
                let app_menu = Submenu::with_items(
                    handle,
                    "VNCove",
                    true,
                    &[
                        &PredefinedMenuItem::about(handle, Some("About VNCove"), None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::services(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::hide(handle, None)?,
                        &PredefinedMenuItem::hide_others(handle, None)?,
                        &PredefinedMenuItem::show_all(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::quit(handle, None)?,
                    ],
                )?;

                let file_menu = Submenu::with_items(
                    handle,
                    "File",
                    true,
                    &[
                        &MenuItem::with_id(
                            handle,
                            "import_title",
                            "Add Visual Novel…",
                            true,
                            Some("CmdOrCtrl+O"),
                        )?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::close_window(handle, None)?,
                    ],
                )?;

                let edit_menu = Submenu::with_items(
                    handle,
                    "Edit",
                    true,
                    &[
                        &PredefinedMenuItem::undo(handle, None)?,
                        &PredefinedMenuItem::redo(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::cut(handle, None)?,
                        &PredefinedMenuItem::copy(handle, None)?,
                        &PredefinedMenuItem::paste(handle, None)?,
                        &PredefinedMenuItem::select_all(handle, None)?,
                    ],
                )?;

                let view_menu = Submenu::with_items(
                    handle,
                    "View",
                    true,
                    &[&PredefinedMenuItem::fullscreen(handle, None)?],
                )?;

                let window_menu = Submenu::with_items(
                    handle,
                    "Window",
                    true,
                    &[
                        &PredefinedMenuItem::minimize(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::bring_all_to_front(handle, None)?,
                    ],
                )?;

                let help_menu = Submenu::with_items(
                    handle,
                    "Help",
                    true,
                    &[
                        &MenuItem::with_id(
                            handle,
                            "open_help",
                            "VNCove Help & Shortcuts…",
                            true,
                            // ? alone opens it. macOS keeps Cmd+? for the search field of this menu.
                            None::<&str>,
                        )?,
                        &MenuItem::with_id(
                            handle,
                            "open_tour",
                            "Relaunch Setup Tour…",
                            true,
                            None::<&str>,
                        )?,
                        &MenuItem::with_id(
                            handle,
                            "report_problem",
                            "Report a Problem…",
                            true,
                            None::<&str>,
                        )?,
                        &PredefinedMenuItem::separator(handle)?,
                        &MenuItem::with_id(
                            handle,
                            "open_vndb",
                            "Visit VNDB.org…",
                            true,
                            None::<&str>,
                        )?,
                        &MenuItem::with_id(
                            handle,
                            "open_github",
                            "GitHub Repository…",
                            true,
                            None::<&str>,
                        )?,
                    ],
                )?;

                let menu = Menu::with_items(
                    handle,
                    &[
                        &app_menu,
                        &file_menu,
                        &edit_menu,
                        &view_menu,
                        &window_menu,
                        &help_menu,
                    ],
                )?;
                menu.set_as_app_menu()?;

                app.on_menu_event(|app, event| {
                    let id = event.id().as_ref();
                    match id {
                        "import_title" => {
                            let _ = app.emit("vncove-open-import", ());
                        }
                        "open_help" => {
                            let _ = app.emit("vncove-open-help", ());
                        }
                        "report_problem" => {
                            let _ = app.emit("vncove-report-problem", ());
                        }
                        "open_tour" => {
                            let _ = app.emit("vncove-open-tour", ());
                        }
                        _ => {}
                    }
                });
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_all_games,
            get_shelf_lists,
            create_shelf_list,
            rename_shelf_list,
            delete_shelf_list,
            add_games_to_shelf_list,
            remove_games_from_shelf_list,
            get_game,
            update_game,
            delete_game,
            pickers::pick_game_source,
            pickers::pick_game_folder,
            pickers::pick_sync_folder,
            get_sync_folder,
            pickers::pick_library_folder,
            pickers::pick_file,
            pickers::pick_export_file,
            pickers::pick_batch_zips,
            search_vndb,
            link_vndb,
            suggest_vndb_match,
            analyze_source,
            suggest_vndb_for_queries,
            telemetry::commands::commit_import,
            telemetry::commands::update_install,
            find_import_matches,
            upgrade_demo_to_full,
            transfer_game_saves,
            telemetry::commands::launch_game,
            title_is_running,
            title_appears_ready,
            end_play_session_cmd,
            heartbeat_play_session,
            update_reading_session_cmd,
            adopt_all_remote_versions,
            rescan_missing_versions,
            get_saves,
            detect_spark_sync_status,
            sync_saves_with_spark,
            reconcile_cloud_reading_time,
            get_spark_slot_diffs,
            resolve_spark_slot,
            scan_icloud_spark_games,
            pull_icloud_spark_game,
            pull_all_icloud_spark_games,
            download_game_build,
            cancel_game_download,
            get_cores_catalog,
            telemetry::commands::backup_save,
            telemetry::commands::restore_save,
            telemetry::commands::save_history,
            history_screenshot,
            export_game_progress,
            import_game_progress,
            get_library_path,
            set_library_path,
            open_path_in_file_manager,
            list_renpy_sdks,
            suited_renpy_sdk,
            list_renpy_sdk_catalog,
            download_renpy_sdk,
            register_renpy_sdk,
            remove_renpy_sdk,
            pickers::pick_renpy_sdk_folder,
            check_game_updates,
            check_all_game_updates,
            get_pending_updates,
            get_game_updates,
            dismiss_game_update,
            list_game_links,
            add_game_link,
            update_game_link,
            delete_game_link,
            extract_game_art,
            list_game_art,
            art_duplicate_groups,
            toggle_art_favorite,
            update_art_notes,
            set_art_as_game_cover,
            reveal_art_in_file_manager,
            extract_text_units,
            apply_translation,
            disable_translation,
            re_enable_translation,
            get_reading_tools_status,
            read_string_map_file,
            apple_translate_available,
            run_apple_translate_batch,
            cancel_apple_translate,
            apply_fonts,
            apply_font_preset,
            disable_fonts,
            get_sandbox_info,
            audit_game_security,
            telemetry::commands::toggle_game_sandbox,
            telemetry::commands::get_reports,
            telemetry::commands::choose_reports,
            telemetry::commands::delete_report_data,
            telemetry::commands::get_problem,
            telemetry::commands::answer_unexpected_close,
            telemetry::commands::count_feature,
            telemetry::commands::note_interface_error,
            reveal_sandbox_folder,
            log_reading_session,
            list_reading_sessions,
            delete_reading_session,
            update_reading_session_notes,
            get_daily_reading_stats,
            list_game_routes,
            upsert_game_route,
            delete_game_route,
            clear_game_routes,
            save_game_routes_batch,
            list_game_route_choices,
            upsert_game_route_choice,
            delete_game_route_choice,
            set_game_route_spoiler_policy,
            list_game_characters,
            refresh_game_characters,
            delete_game_character,
            clear_game_characters,
            pin_character_save,
            scan_game_characters,
            portrait_refresh::ensure_character_scan,
            portrait_refresh::refresh_played_portraits,
            set_game_length_override,
            set_game_progress_offset,
            estimate_game_script_length,
            game_has_protected_archives,
            scan_game_routes,
            get_route_guide,
            upsert_game_character,
            update_character_notes,
            toggle_character_met,
            extract_game_music,
            list_game_music,
            open_game_music_folder,
            clear_game_music,
            check_folder_is_batch,
            scan_batch_sources,
            cancel_batch_scan,
            telemetry::commands::commit_batch_import,
            cancel_batch_import,
            start_vndb_enrichment,
            cancel_vndb_enrichment,
            get_ask_unverified,
            set_ask_unverified,
            get_launch_approval,
            get_launch_protection,
            get_private_copy,
            reset_private_copy,
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                telemetry::close();
            }
        });
}

#[cfg(test)]
mod tests {
    /// The system refuses a window call without its permission, and only when it is made.
    #[test]
    fn every_window_call_of_the_interface_is_permitted() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let json = |file: &str| serde_json::from_slice::<serde_json::Value>(&fs::read(here.join(file)).unwrap()).unwrap();
        let (capability, known) = (json("capabilities/default.json"), json("gen/schemas/acl-manifests.json"));
        let lists = |list: &serde_json::Value, name: &str| list.as_array().unwrap().iter().any(|item| item == name);
        assert!(lists(&capability["permissions"], "core:default"));
        let mut calls = 0;
        for file in GameFiles::default().and(&here.join("../src")).files(&here.join("../src")) {
            let name = file.file_name().to_string_lossy();
            if !(name.ends_with(".ts") || name.ends_with(".tsx")) || name.contains(".test.") {
                continue;
            }
            let text = fs::read_to_string(file.path()).unwrap();
            for (getter, kind) in [("getCurrentWindow()", "core:window"), ("getCurrentWebview()", "core:webview")] {
                for after in text.split(getter).skip(1) {
                    let method: String = after.trim_start().trim_start_matches(['?', '.']).chars().take_while(char::is_ascii_alphanumeric).collect();
                    assert!(!method.is_empty(), "{name}: call {getter} and its method in one go, so that this test sees it");
                    calls += 1;
                    // These only listen, which every page may.
                    if method.starts_with("on") {
                        continue;
                    }
                    let permission = method.chars().fold("allow-".to_string(), |all, c| {
                        if c.is_ascii_uppercase() { format!("{all}-{}", c.to_ascii_lowercase()) } else { format!("{all}{c}") }
                    });
                    assert!(
                        lists(&capability["permissions"], &format!("{kind}:{permission}"))
                            || lists(&known[kind]["default_permission"]["permissions"], &permission),
                        "{name} calls {method}, but capabilities/default.json lacks {kind}:{permission}"
                    );
                }
            }
        }
        assert!(calls >= 4, "only {calls} calls found");
    }

    #[test]
    fn a_new_title_claims_no_development_status() {
        let temp = tempfile::tempdir().unwrap();
        let game = new_game_from_import(temp.path(), None, None, &GameFeatureOptions::default()).unwrap();
        assert_eq!(game.dev_status, "unknown");
    }

    #[test]
    fn an_update_says_that_the_previous_version_was_kept_only_if_it_is_there() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Title-1.0");
        assert_eq!(install_note(Some(&folder)), "Install updated via VNCove");
        assert_eq!(install_note(None), "Install updated via VNCove");
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(install_note(Some(&folder)), "Install updated via VNCove (previous version kept at Title-1.0)");
    }

    #[test]
    fn vndb_without_a_status_leaves_the_stored_one() {
        let temp = tempfile::tempdir().unwrap();
        let mut game = new_game_from_import(temp.path(), None, None, &GameFeatureOptions::default()).unwrap();
        let mut link = |status: &str| {
            let detail = serde_json::json!({ "id": "v1", "title": "Title", "dev_status": status, "dev_status_label": "" });
            apply_vndb_detail(&mut game, serde_json::from_value(detail).unwrap());
            game.dev_status.clone()
        };
        assert_eq!(link("in_development"), "in_development");
        assert_eq!(link("unknown"), "in_development");
        assert_eq!(link("completed"), "completed");
    }

    #[test]
    fn vndb_fills_in_store_pages_but_replaces_none() {
        let temp = tempfile::tempdir().unwrap();
        let detail = || serde_json::json!({
            "id": "v1", "title": "Title", "dev_status": "unknown", "dev_status_label": "",
            "itch_url": "https://studio.itch.io/game", "patreon_url": "https://www.patreon.com/vndb",
        });
        let own = Some("https://creator.itch.io/game".to_string());
        for (known, itch) in [(None, "https://studio.itch.io/game"), (Some(" ".into()), "https://studio.itch.io/game"), (own, "https://creator.itch.io/game")] {
            let mut game = new_game_from_import(temp.path(), None, None, &GameFeatureOptions::default()).unwrap();
            game.itch_url = known;
            apply_vndb_detail(&mut game, serde_json::from_value(detail()).unwrap());
            assert_eq!(game.itch_url.as_deref(), Some(itch));
            assert_eq!(game.patreon_url.as_deref(), Some("https://www.patreon.com/vndb"));
        }
    }

    #[test]
    fn a_late_cover_replaces_nothing_the_reader_did_meanwhile() {
        let cover = vndb::Cover::of(b"from VNDB");
        type Change = fn(&rusqlite::Connection, Game);
        let cases: [(&str, Option<&str>, Change, bool); 6] = [
            ("nothing", None, |_, _| {}, true),
            ("nothing, and it had a cover", Some("/covers/old.png"), |_, _| {}, true),
            ("something else", None, |conn, game| db::update_game(conn, &Game { notes: Some("New".into()), ..game }).unwrap(), true),
            ("chose a cover", None, |conn, game| db::update_game(conn, &Game { cover_image: Some("/mine.png".into()), ..game }).unwrap(), false),
            ("linked another entry", None, |conn, game| db::update_game(conn, &Game { vndb_id: Some("v2".into()), ..game }).unwrap(), false),
            ("removed the title", None, |conn, game| db::delete_game(conn, &game.id).unwrap(), false),
        ];
        for (case, had, change, arrives) in cases {
            let temp = tempfile::tempdir().unwrap();
            let conn = db::init_db(temp.path()).unwrap();
            let mut linked = new_game_from_import(temp.path(), None, None, &GameFeatureOptions::default()).unwrap();
            (linked.vndb_id, linked.cover_image) = (Some("v1".into()), had.map(Into::into));
            db::add_game(&conn, &linked).unwrap();
            change(&conn, linked.clone());
            let before = db::get_game(&conn, &linked.id).unwrap();

            let shown = set_arrived_cover(&conn, temp.path(), &linked, &cover).unwrap();
            let after = db::get_game(&conn, &linked.id).unwrap();
            let file = temp.path().join("covers").join(format!("{}-v1.jpg", linked.id));
            assert_eq!((shown.is_some(), file.exists()), (arrives, arrives), "{case}");
            let expected = before.map(|game| if arrives { Game { cover_image: Some(file.to_string_lossy().into()), ..game } } else { game });
            assert_eq!(serde_json::to_value(after).unwrap(), serde_json::to_value(expected).unwrap(), "{case}");
        }
    }

    #[test]
    fn a_missing_game_folder_is_reported_before_the_approval_question() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Title");
        fs::create_dir_all(&folder).unwrap();
        let ad = temp.path().join("app-data");
        let mut game = new_game_from_import(&folder, None, None, &GameFeatureOptions::default()).unwrap();
        let check = |game: &Game| tauri::async_runtime::block_on(check_can_start(game, &ad, true, None));

        // With the folder there, an unapproved title is asked about.
        assert_eq!(check(&game), Err(security::approval::NEEDS_APPROVAL.to_string()));

        game.path = temp.path().join("Moved away").to_string_lossy().into_owned();
        assert_eq!(check(&game), Err("GAME_MISSING".to_string()));
    }

    #[test]
    fn a_title_whose_files_the_reader_added_is_a_normal_one() {
        let temp = tempfile::tempdir().unwrap();
        let conn = db::init_db(temp.path()).unwrap();
        for id in ["Added", "Still empty"] {
            let folder = temp.path().join(id);
            fs::create_dir_all(folder.join("game/saves")).unwrap();
            fs::write(folder.join("game/saves/1-1-LT1.save"), b"save").unwrap();
            let mut game = new_game_from_import(&folder, None, None, &GameFeatureOptions::default()).unwrap();
            (game.id, game.missing_build) = (id.into(), true);
            db::add_game(&conn, &game).unwrap();
        }
        let marked = || {
            let mut games = db::get_all_games(&conn).unwrap();
            note_added_files(&conn, &mut games).unwrap();
            let marked = |game: &&Game| game.missing_build;
            let shown: Vec<_> = games.iter().filter(marked).map(|game| game.id.clone()).collect();
            let kept: Vec<_> = db::get_all_games(&conn).unwrap().iter().filter(marked).map(|game| game.id.clone()).collect();
            assert_eq!(shown, kept);
            shown.len()
        };
        assert_eq!(marked(), 2);
        fs::write(temp.path().join("Added/game/script.rpyc"), b"").unwrap();
        assert_eq!(marked(), 1);
        assert!(!db::get_game(&conn, "Added").unwrap().unwrap().missing_build);
    }

    #[test]
    fn only_a_title_taken_from_the_folder_is_replaced_by_a_match() {
        for (title, folder, replaced) in [
            ("PaperBoat-1.2-pc", "PaperBoat-1.2-pc", true),
            ("Lantern", "Lantern-1.2-pc", true),
            ("Paper Boat", "PaperBoat-1.2-pc", false),
            ("Lantern", "PaperBoat-1.2-pc", false),
            ("Lantern-2", "game", false),
        ] {
            assert_eq!(is_folder_title(title, &Path::new("/x").join(folder)), replaced, "{title}");
        }
    }

    #[test]
    fn a_title_with_only_saves_is_not_opened() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Title");
        fs::create_dir_all(folder.join("game/saves")).unwrap();
        fs::write(folder.join("game/saves/1-1-LT1.save"), b"save").unwrap();
        let ad = temp.path().join("app-data");
        let mut game = new_game_from_import(&folder, None, None, &GameFeatureOptions::default()).unwrap();
        game.missing_build = true;
        let check = |ask: bool| tauri::async_runtime::block_on(check_can_start(&game, &ad, ask, None));

        // Said before the approval question, and without it.
        assert_eq!(check(true), Err("NO_GAME_FILES".to_string()));
        assert_eq!(check(false), Err("NO_GAME_FILES".to_string()));

        // The reader put the files there by hand.
        fs::write(folder.join("game/script.rpyc"), b"").unwrap();
        assert_eq!(check(false), Ok(()));
    }

    #[test]
    fn an_sdk_to_try_counts_for_one_launch_only() {
        let temp = tempfile::tempdir().unwrap();
        let conn = db::init_db(temp.path()).unwrap();
        let mut game = new_game_from_import(temp.path(), None, None, &GameFeatureOptions::default()).unwrap();
        for pinned in [None, Some("/sdks/7.4.2".to_string())] {
            game.id = format!("{pinned:?}");
            game.pinned_runtime = pinned.clone();
            db::add_game(&conn, &game).unwrap();
            let opened = |runtime: Option<&str>| title_to_open(&conn, &game.id, runtime.map(Into::into)).unwrap().pinned_runtime;
            assert_eq!(opened(Some("/sdks/7.8.3")).as_deref(), Some("/sdks/7.8.3"));
            assert_eq!(db::get_game(&conn, &game.id).unwrap().unwrap().pinned_runtime, pinned);
            assert_eq!(opened(None), pinned);
        }
    }

    #[test]
    fn a_title_remembers_the_sdk_it_was_last_opened_with() {
        let temp = tempfile::tempdir().unwrap();
        let conn = db::init_db(temp.path()).unwrap();
        let game = new_game_from_import(temp.path(), None, None, &GameFeatureOptions::default()).unwrap();
        db::add_game(&conn, &game).unwrap();
        let sdk = temp.path().join("renpy-7.8.3-sdk");
        let after = |sdk: Option<&Path>| {
            note_opened(&conn, &game.id, sdk).unwrap();
            let game = db::get_game(&conn, &game.id).unwrap().unwrap();
            assert!(game.last_played.is_some());
            game.last_sdk
        };
        assert_eq!(after(None), None);
        assert_eq!(after(Some(&sdk)).as_deref(), Some("7.8.3"));
        // Its own engine, or an SDK that is only being tried.
        assert_eq!(after(None).as_deref(), Some("7.8.3"));
    }

    #[test]
    fn asset_grants_cover_the_title_folder_and_outside_covers() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("Title");
        fs::create_dir_all(&game).unwrap();
        let inner_cover = game.join("cover.png");
        let outer_cover = temp.path().join("Pictures").join("cover.png");
        let g = game.to_str().unwrap();

        assert_eq!(game_asset_grants(g, None), vec![(game.clone(), true)]);
        assert_eq!(game_asset_grants(g, inner_cover.to_str()), vec![(game.clone(), true)]);
        assert_eq!(
            game_asset_grants(g, outer_cover.to_str()),
            vec![(game.clone(), true), (outer_cover.clone(), false)]
        );

        // A single-file title grants its folder.
        let exe = game.join("Title.exe");
        fs::write(&exe, b"").unwrap();
        assert_eq!(game_asset_grants(exe.to_str().unwrap(), None), vec![(game.clone(), true)]);
    }

    #[test]
    fn asset_grants_never_include_a_filesystem_root_or_relative_path() {
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        assert!(game_asset_grants(root, None).is_empty());
        assert!(game_asset_grants("", None).is_empty());
        assert!(game_asset_grants("relative/game", Some("cover.png")).is_empty());
    }

    #[test]
    fn only_granted_paths_open_in_the_file_manager() {
        let temp = tempfile::tempdir().unwrap();
        let (game, other) = (temp.path().join("Title"), temp.path().join("Title 2"));
        fs::create_dir_all(game.join("game")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let cover = temp.path().join("cover.png");
        fs::write(&cover, b"").unwrap();
        let grants = [(game.clone(), true), (cover.clone(), false)];

        assert!(path_is_granted(&game, &grants));
        assert!(path_is_granted(&game.join("game"), &grants));
        assert!(path_is_granted(&cover, &grants));
        assert!(!path_is_granted(&other, &grants));
        assert!(!path_is_granted(temp.path(), &grants));
        assert!(!path_is_granted(&game.join("..").join("Title 2"), &grants));
        assert!(!path_is_granted(&game.join("missing"), &grants));
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn app_bundles_are_selected_and_never_opened() {
        let temp = tempfile::tempdir().unwrap();
        let app = temp.path().join("Title.app");
        fs::create_dir_all(&app).unwrap();
        let args = |p: &Path| file_manager_command(p).get_args().map(|a| a.to_owned()).collect::<Vec<_>>();
        assert_eq!(args(&app), ["-R".as_ref(), app.as_os_str()]);
        let folder = temp.path().join("Title-1.0");
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(args(&folder), [folder.as_os_str()]);
    }

    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vn_reader_lib_test_{}_{}",
            name,
            Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_failed_launch_can_be_retried_at_once_but_a_double_click_opens_one() {
        let first = Opening::begin("retry").unwrap();
        assert!(Opening::begin("retry").is_none());
        assert!(Opening::begin("another").is_some());
        drop(first);
        let mut second = Opening::begin("retry").expect("a failed launch must not block the next");
        second.opened = true;
        drop(second);
        assert!(Opening::begin("retry").is_none());
    }

    #[test]
    fn explicit_title_override_beats_renpy_metadata_title() {
        let dir = temp_dir("renpy_explicit_title");
        let game_dir = dir.join("game");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(
            game_dir.join("options.rpy"),
            "define config.name = _(\"Discovered Metadata Title\")\n",
        )
        .unwrap();

        let game = new_game_from_import(
            &dir,
            Some("  User Picked Title  ".into()),
            Some(Engine::RenPy),
            &GameFeatureOptions::default(),
        )
        .unwrap();
        assert_eq!(game.title, "User Picked Title");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn explicit_title_override_beats_rpgmaker_metadata_title() {
        let dir = temp_dir("rpgmaker_explicit_title");
        let data_dir = dir.join("www").join("data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(
            data_dir.join("System.json"),
            r#"{"gameTitle": "RPG Maker Discovered"}"#,
        )
        .unwrap();

        let game = new_game_from_import(
            &dir,
            Some("VNDB Chosen Title".into()),
            Some(Engine::RpgMaker),
            &GameFeatureOptions::default(),
        )
        .unwrap();
        assert_eq!(game.title, "VNDB Chosen Title");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_or_none_title_override_uses_discovered_metadata_title() {
        let dir = temp_dir("renpy_default_title");
        let game_dir = dir.join("game");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(
            game_dir.join("options.rpy"),
            "define config.name = _(\"Discovered Metadata Title\")\n",
        )
        .unwrap();

        let none_game = new_game_from_import(
            &dir,
            None,
            Some(Engine::RenPy),
            &GameFeatureOptions::default(),
        )
        .unwrap();
        assert_eq!(none_game.title, "Discovered Metadata Title");

        let blank_game = new_game_from_import(
            &dir,
            Some("   ".into()),
            Some(Engine::RenPy),
            &GameFeatureOptions::default(),
        )
        .unwrap();
        assert_eq!(blank_game.title, "Discovered Metadata Title");

        let _ = fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn run_blocking_with_timeout_returns_ok_within_limit() {
        let res = run_blocking_with_timeout(Duration::from_secs(1), "timed out", || Ok(42)).await;
        assert_eq!(res, Ok(42));
    }

    #[tokio::test]
    async fn run_blocking_with_timeout_returns_error_when_stalled() {
        let res: Result<(), String> =
            run_blocking_with_timeout(Duration::from_millis(20), "save probe timed out", || {
                std::thread::sleep(Duration::from_millis(200));
                Ok(())
            })
            .await;
        assert_eq!(res, Err("save probe timed out".to_string()));
    }

    #[tokio::test]
    async fn run_blocking_with_timeout_propagates_inner_error() {
        let res: Result<(), String> =
            run_blocking_with_timeout(Duration::from_secs(1), "timed out", || {
                Err("disk error".to_string())
            })
            .await;
        assert_eq!(res, Err("disk error".to_string()));
    }
}
