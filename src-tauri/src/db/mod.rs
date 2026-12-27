use rusqlite::{Connection, Result, params, OptionalExtension, types::ValueRef};
use std::path::Path;
use serde::{Serialize, Deserialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub title: String,
    pub engine: String,
    pub path: String,
    pub cover_image: Option<String>,
    pub vndb_id: Option<String>,
    pub status: String,
    pub dev_status: String,
    pub rating: Option<i32>,
    pub notes: Option<String>,
    pub date_added: String,
    pub last_played: Option<String>,
    pub play_time_secs: i64,
    pub version: Option<String>,
    pub itch_url: Option<String>,
    pub patreon_url: Option<String>,
    pub vndb_rating: Option<f64>,
    pub vndb_description: Option<String>,
    pub developer: Option<String>,
    pub publishers: Option<String>,
    pub vndb_length: Option<String>,
    pub vndb_relations: Option<String>,
    /// Contained by the operating system; see `containment`. Its home is under app-data sandboxes.
    #[serde(default = "crate::default_true")]
    pub sandboxed: bool,
    /// Prefer managed library install tree for this title.
    #[serde(default)]
    pub managed_install: bool,
    #[serde(default)]
    pub missing_build: bool,
    /// No network for this title. Only enforced while it is sandboxed.
    #[serde(default = "crate::default_true")]
    pub block_network: bool,
    /// Path or label of managed Ren'Py SDK (empty = use game bundle).
    #[serde(default)]
    pub renpy_sdk: Option<String>,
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
    pub auto_extract_music: bool,
    #[serde(default)]
    pub pinned_runtime: Option<String>,
    /// The version of the SDK that the title last ran on, if it ran on one.
    #[serde(default)]
    pub last_sdk: Option<String>,
    #[serde(default)]
    pub last_update_check_at: Option<String>,
    #[serde(default)]
    pub tweaks: Option<String>,
    #[serde(default)]
    pub keep_old_versions: Option<String>,
    #[serde(default)]
    pub route_tracking_mode: Option<String>,
    /// Reader-set typical length in minutes. Takes precedence over VNDB and the script estimate.
    #[serde(default)]
    pub length_override_minutes: Option<i64>,
    /// Story length estimated from the game's own script (all routes), in minutes.
    #[serde(default)]
    pub script_length_minutes: Option<i64>,
    /// Words of dialogue, narration and choices the script estimate was derived from.
    #[serde(default)]
    pub script_word_count: Option<i64>,
    /// Minutes of story credited on top of tracked play time (reading done elsewhere, or
    /// a skip to catch up). May be negative when tracked time overstates progress.
    #[serde(default)]
    pub progress_offset_minutes: Option<f64>,
    /// How the Routes view hides spoilers: "off", "marked" or "unreached". None = "marked".
    #[serde(default)]
    pub route_spoiler_policy: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Partial update: only keys present in the JSON object are applied.
/// Explicit JSON `null` clears nullable fields (rating, notes, etc.).
#[derive(Debug, Deserialize)]
pub struct UpdateGame {
    pub id: String,
    #[serde(flatten)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

const GAME_SELECT_COLS: &str = "id, title, path, engine, cover_image, vndb_id, status, dev_status, rating, notes, date_added, last_played, play_time_secs, version, itch_url, patreon_url, vndb_rating, vndb_description, developer, publishers, vndb_length, vndb_relations, COALESCE(sandboxed, 0), COALESCE(managed_install, 0), COALESCE(block_network, 0), renpy_sdk, COALESCE(override_annoyances, 0), COALESCE(a11y_tts, 0), COALESCE(a11y_fonts, 0), COALESCE(a11y_translate, 0), COALESCE(auto_extract_art, 0), COALESCE(auto_extract_music, 0), pinned_runtime, last_update_check_at, tweaks, keep_old_versions, route_tracking_mode, length_override_minutes, script_length_minutes, script_word_count, progress_offset_minutes, route_spoiler_policy, missing_build, last_sdk";

/// Read last_played whether stored as ISO text or legacy unix seconds.
fn row_opt_timestamp(row: &rusqlite::Row<'_>, idx: usize) -> Result<Option<String>> {
    match row.get_ref(idx)? {
        ValueRef::Null => Ok(None),
        ValueRef::Text(t) => {
            let s = String::from_utf8_lossy(t).into_owned();
            if s.is_empty() {
                Ok(None)
            } else if s.chars().all(|c| c.is_ascii_digit()) {
                if let Ok(secs) = s.parse::<i64>() {
                    Ok(chrono::DateTime::from_timestamp(secs, 0).map(|d| d.to_rfc3339()))
                } else {
                    Ok(Some(s))
                }
            } else {
                Ok(Some(s))
            }
        }
        ValueRef::Integer(i) => {
            Ok(chrono::DateTime::from_timestamp(i, 0).map(|d| d.to_rfc3339()))
        }
        _ => Ok(None),
    }
}

fn map_game_row(row: &rusqlite::Row<'_>) -> Result<Game> {
    Ok(Game {
        id: row.get(0)?,
        title: row.get(1)?,
        path: row.get(2)?,
        engine: row.get(3)?,
        cover_image: row.get(4)?,
        vndb_id: row.get(5)?,
        status: row.get::<_, Option<String>>(6)?.unwrap_or_else(|| "unread".into()),
        dev_status: row.get::<_, Option<String>>(7)?.unwrap_or_else(|| "unknown".into()),
        rating: row.get(8)?,
        notes: row.get(9)?,
        date_added: row.get::<_, Option<String>>(10)?.unwrap_or_else(|| {
            chrono::Utc::now().to_rfc3339()
        }),
        last_played: row_opt_timestamp(row, 11)?,
        play_time_secs: row.get::<_, Option<i64>>(12)?.unwrap_or(0),
        version: row.get(13)?,
        itch_url: row.get(14)?,
        patreon_url: row.get(15)?,
        vndb_rating: row.get(16)?,
        vndb_description: row.get(17)?,
        developer: row.get(18)?,
        publishers: row.get(19)?,
        vndb_length: row.get(20)?,
        vndb_relations: row.get(21)?,
        sandboxed: row
            .get::<_, Option<i64>>(22)?
            .map(|v| v != 0)
            .unwrap_or(false),
        managed_install: row
            .get::<_, Option<i64>>(23)?
            .map(|v| v != 0)
            .unwrap_or(false),
        block_network: row
            .get::<_, Option<i64>>(24)?
            .map(|v| v != 0)
            .unwrap_or(false),
        renpy_sdk: row.get(25)?,
        override_annoyances: row
            .get::<_, Option<i64>>(26)?
            .map(|v| v != 0)
            .unwrap_or(false),
        a11y_tts: row
            .get::<_, Option<i64>>(27)?
            .map(|v| v != 0)
            .unwrap_or(false),
        a11y_fonts: row
            .get::<_, Option<i64>>(28)?
            .map(|v| v != 0)
            .unwrap_or(false),
        a11y_translate: row
            .get::<_, Option<i64>>(29)?
            .map(|v| v != 0)
            .unwrap_or(false),
        auto_extract_art: row
            .get::<_, Option<i64>>(30)?
            .map(|v| v != 0)
            .unwrap_or(false),
        auto_extract_music: row
            .get::<_, Option<i64>>(31)?
            .map(|v| v != 0)
            .unwrap_or(false),
        pinned_runtime: row.get(32)?,
        last_update_check_at: row.get(33)?,
        tweaks: row.get(34)?,
        keep_old_versions: row.get(35)?,
        route_tracking_mode: row.get(36)?,
        length_override_minutes: row.get(37)?,
        script_length_minutes: row.get(38)?,
        script_word_count: row.get(39)?,
        progress_offset_minutes: row.get(40)?,
        route_spoiler_policy: row.get(41)?,
        missing_build: row.get(42)?,
        last_sdk: row.get(43)?,
        tags: Vec::new(),
    })
}

fn column_exists(conn: &Connection, table: &str, column: &str) -> Result<bool> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({})", table))?;
    let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for c in cols {
        if c? == column {
            return Ok(true);
        }
    }
    Ok(false)
}

fn ensure_column(conn: &Connection, table: &str, column: &str, decl: &str) -> Result<()> {
    if !column_exists(conn, table, column)? {
        conn.execute(
            &format!("ALTER TABLE {} ADD COLUMN {} {}", table, column, decl),
            [],
        )?;
    }
    Ok(())
}

/// Move route spoilers from "inferred from the ending type" to a flag on each route.
fn migrate_route_spoilers(conn: &Connection) -> Result<()> {
    // Spoilers used to be inferred from the ending type. They are now a flag on each route,
    // so carry the old behaviour over once for true endings (the one kind worth hiding by default).
    let routes_had_spoiler_flag = column_exists(conn, "game_routes", "is_spoiler")?;
    ensure_column(conn, "game_routes", "is_spoiler", "INTEGER NOT NULL DEFAULT 0")?;
    if !routes_had_spoiler_flag {
        let _ = conn.execute("UPDATE game_routes SET is_spoiler = 1 WHERE ending_type = 'true'", []);
    }
    // The old setup wizard saved routes of unmet characters as "??? - Good Ending" for good.
    // Give them their real name back and hide them with the flag instead.
    let _ = conn.execute(
        "UPDATE game_routes
            SET route_name = (SELECT name FROM game_characters WHERE game_characters.id = game_routes.character_id)
                             || substr(route_name, 4),
                is_spoiler = 1
          WHERE route_name LIKE '??? - %'
            AND character_id IN (SELECT id FROM game_characters)",
        [],
    );
    Ok(())
}

/// Migrate older schemas (playtime_seconds / integer last_played) into the UI contract.
fn migrate_schema(conn: &Connection) -> Result<()> {
    // New columns (no-ops if already present)
    ensure_column(conn, "games", "status", "TEXT DEFAULT 'unread'")?;
    ensure_column(conn, "games", "dev_status", "TEXT DEFAULT 'unknown'")?;
    ensure_column(conn, "games", "rating", "INTEGER")?;
    ensure_column(conn, "games", "notes", "TEXT")?;
    ensure_column(conn, "games", "date_added", "TEXT")?;
    ensure_column(conn, "games", "version", "TEXT")?;
    ensure_column(conn, "games", "itch_url", "TEXT")?;
    ensure_column(conn, "games", "patreon_url", "TEXT")?;
    ensure_column(conn, "games", "vndb_rating", "REAL")?;
    ensure_column(conn, "games", "vndb_description", "TEXT")?;
    ensure_column(conn, "games", "developer", "TEXT")?;
    ensure_column(conn, "games", "publishers", "TEXT")?;
    ensure_column(conn, "games", "vndb_length", "TEXT")?;
    ensure_column(conn, "games", "vndb_relations", "TEXT")?;
    ensure_column(conn, "games", "play_time_secs", "INTEGER DEFAULT 0")?;
    ensure_column(conn, "games", "sandboxed", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "managed_install", "INTEGER NOT NULL DEFAULT 0")?;
    // Older releases marked some linked folders as managed. Require a separate
    // record of the destination before deleting a managed copy.
    ensure_column(conn, "games", "owned_install_path", "TEXT")?;
    if !column_exists(conn, "games", "missing_build")? {
        ensure_column(conn, "games", "missing_build", "INTEGER NOT NULL DEFAULT 0")?;
        let mut query = conn.prepare("SELECT id, path FROM games WHERE managed_install = 1 AND engine = 'renpy' AND notes = ?1")?;
        let rows = query.query_map(["iCloud saves connected. Download the game files to play on desktop."],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, path) = row?;
            let root = Path::new(&path);
            if crate::game_files::GameFiles::title(root).is_dir(&root.join("game/saves")) && !crate::saves::spark_sync::is_game_installed(root) {
                conn.execute("UPDATE games SET missing_build = 1 WHERE id = ?1", [id])?;
            }
        }
    }
    ensure_column(conn, "games", "block_network", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "renpy_sdk", "TEXT")?;
    ensure_column(conn, "games", "override_annoyances", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "a11y_tts", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "a11y_fonts", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "a11y_translate", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "auto_extract_art", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "auto_extract_music", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "games", "pinned_runtime", "TEXT")?;
    ensure_column(conn, "games", "last_sdk", "TEXT")?;
    ensure_column(conn, "games", "last_update_check_at", "TEXT")?;
    ensure_column(conn, "games", "tweaks", "TEXT DEFAULT '{}'")?;
    ensure_column(conn, "games", "keep_old_versions", "TEXT DEFAULT 'ask'")?;
    // Migrate legacy override_annoyances to explicit per-feature tweaks
    let _ = conn.execute(
        "UPDATE games SET tweaks = '{\"skip_splashscreen\":true,\"force_windowed\":true}' WHERE override_annoyances = 1 AND (tweaks IS NULL OR tweaks = '' OR tweaks = '{}')",
        [],
    );
    ensure_column(conn, "updates", "status", "TEXT NOT NULL DEFAULT 'pending'")?;
    ensure_column(conn, "games", "route_tracking_mode", "TEXT")?;
    ensure_column(conn, "games", "length_override_minutes", "INTEGER")?;
    ensure_column(conn, "games", "script_length_minutes", "INTEGER")?;
    ensure_column(conn, "games", "script_word_count", "INTEGER")?;
    ensure_column(conn, "games", "progress_offset_minutes", "REAL")?;
    ensure_column(conn, "game_routes", "character_id", "TEXT")?;
    let _ = conn.execute("CREATE INDEX IF NOT EXISTS idx_routes_char_id ON game_routes(character_id);", []);
    ensure_column(conn, "game_routes", "save_file_path", "TEXT")?;
    ensure_column(conn, "game_routes", "save_slot_id", "TEXT")?;
    ensure_column(conn, "game_routes", "save_name", "TEXT")?;
    migrate_route_spoilers(conn)?;
    ensure_column(conn, "games", "route_spoiler_policy", "TEXT")?;
    ensure_column(conn, "game_routes", "script_key", "TEXT")?;
    ensure_column(conn, "game_routes", "save_checkpoint_type", "TEXT")?;
    ensure_column(conn, "game_characters", "aliases", "TEXT")?;
    ensure_column(conn, "game_characters", "revealed_name", "TEXT")?;
    ensure_column(conn, "game_characters", "is_met", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "game_characters", "user_notes", "TEXT")?;
    // The aliases the last scan / VNDB sync produced, so a rescan can tell them apart from
    // ones the reader typed and drop the stale ones.
    ensure_column(conn, "game_characters", "source_aliases", "TEXT")?;
    ensure_column(conn, "games", "cast_scan_key", "TEXT")?;
    ensure_column(conn, "game_characters", "met_override", "INTEGER")?;
    ensure_column(conn, "game_characters", "legacy_met", "INTEGER")?;
    ensure_column(conn, "game_characters", "dialogue_verified", "INTEGER NOT NULL DEFAULT 0")?;
    ensure_column(conn, "game_characters", "pinned_save_id", "TEXT")?;

    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS game_art (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            file_path TEXT NOT NULL,
            file_name TEXT NOT NULL,
            folder TEXT NOT NULL DEFAULT '',
            category TEXT NOT NULL DEFAULT 'other',
            character_id TEXT,
            spoiler_level INTEGER NOT NULL DEFAULT 0,
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_unlocked INTEGER NOT NULL DEFAULT 1,
            width INTEGER,
            height INTEGER,
            file_size_bytes INTEGER,
            palette_json TEXT,
            user_notes TEXT,
            source TEXT NOT NULL DEFAULT 'local',
            created_at TEXT NOT NULL,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE,
            FOREIGN KEY (character_id) REFERENCES game_characters(id) ON DELETE SET NULL
        );
        CREATE INDEX IF NOT EXISTS idx_art_game_lookup ON game_art(game_id, category);
        CREATE INDEX IF NOT EXISTS idx_art_char_id ON game_art(character_id);
        CREATE INDEX IF NOT EXISTS idx_art_fav ON game_art(game_id, is_favorite);",
    )?;
    // last_played may already exist as INTEGER from old schema — add string column only if missing
    // We store ISO strings going forward. If only integer column exists with same name, keep as TEXT conversion via SQL copy below.

    // Copy legacy playtime_seconds → play_time_secs if needed
    if column_exists(conn, "games", "playtime_seconds")? {
        conn.execute(
            "UPDATE games SET play_time_secs = COALESCE(play_time_secs, 0) + COALESCE(CASE WHEN play_time_secs = 0 OR play_time_secs IS NULL THEN playtime_seconds ELSE 0 END, 0)
             WHERE playtime_seconds IS NOT NULL",
            [],
        )?;
        // Simpler reliable copy for rows still at default:
        conn.execute(
            "UPDATE games SET play_time_secs = playtime_seconds WHERE (play_time_secs IS NULL OR play_time_secs = 0) AND playtime_seconds IS NOT NULL AND playtime_seconds != 0",
            [],
        )?;
    }

    // Fill missing date_added
    conn.execute(
        "UPDATE games SET date_added = datetime('now') || 'Z' WHERE date_added IS NULL OR date_added = ''",
        [],
    )?;

    // Normalize status / dev_status defaults
    conn.execute(
        "UPDATE games SET status = 'unread' WHERE status IS NULL OR status = ''",
        [],
    )?;
    conn.execute(
        "UPDATE games SET dev_status = 'unknown' WHERE dev_status IS NULL OR dev_status = ''",
        [],
    )?;

    Ok(())
}

pub fn init_db(app_data_dir: &Path) -> Result<Connection> {
    let db_path = app_data_dir.join("vn_reader.db");
    let conn = Connection::open(&db_path)?;

    conn.execute_batch("PRAGMA foreign_keys = ON;")?;

    conn.execute_batch(
        "
        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS games (
            id TEXT PRIMARY KEY,
            title TEXT NOT NULL,
            path TEXT NOT NULL,
            engine TEXT NOT NULL,
            cover_image TEXT,
            vndb_id TEXT,
            status TEXT DEFAULT 'unread',
            dev_status TEXT DEFAULT 'unknown',
            rating INTEGER,
            notes TEXT,
            date_added TEXT,
            last_played TEXT,
            play_time_secs INTEGER DEFAULT 0,
            version TEXT,
            itch_url TEXT,
            patreon_url TEXT,
            vndb_rating REAL,
            vndb_description TEXT,
            developer TEXT,
            publishers TEXT,
            vndb_length TEXT,
            vndb_relations TEXT,
            sandboxed INTEGER NOT NULL DEFAULT 0,
            managed_install INTEGER NOT NULL DEFAULT 0,
            block_network INTEGER NOT NULL DEFAULT 0,
            renpy_sdk TEXT,
            override_annoyances INTEGER NOT NULL DEFAULT 0,
            a11y_tts INTEGER NOT NULL DEFAULT 0,
            a11y_fonts INTEGER NOT NULL DEFAULT 0,
            a11y_translate INTEGER NOT NULL DEFAULT 0,
            auto_extract_art INTEGER NOT NULL DEFAULT 0,
            auto_extract_music INTEGER NOT NULL DEFAULT 0,
            pinned_runtime TEXT,
            last_sdk TEXT,
            last_update_check_at TEXT,
            tweaks TEXT DEFAULT '{}',
            keep_old_versions TEXT DEFAULT 'ask'
        );
        CREATE TABLE IF NOT EXISTS tags (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            name TEXT UNIQUE NOT NULL
        );
        CREATE TABLE IF NOT EXISTS game_tags (
            game_id TEXT,
            tag_id INTEGER,
            PRIMARY KEY (game_id, tag_id),
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE,
            FOREIGN KEY (tag_id) REFERENCES tags(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS saves (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            game_id TEXT NOT NULL,
            path TEXT NOT NULL,
            backup_path TEXT NOT NULL,
            created_at INTEGER NOT NULL,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS updates (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            game_id TEXT NOT NULL,
            version TEXT,
            notes TEXT,
            source TEXT,
            url TEXT,
            detected_at TEXT,
            status TEXT NOT NULL DEFAULT 'pending',
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS shelf_lists (
            id TEXT PRIMARY KEY,
            name TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL
        );
        CREATE TABLE IF NOT EXISTS shelf_list_games (
            list_id TEXT NOT NULL,
            game_id TEXT NOT NULL,
            position INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (list_id, game_id),
            FOREIGN KEY (list_id) REFERENCES shelf_lists(id) ON DELETE CASCADE,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS game_links (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            provider TEXT NOT NULL,
            url TEXT NOT NULL,
            label TEXT,
            role TEXT NOT NULL DEFAULT 'release',
            check_mode TEXT NOT NULL DEFAULT 'none',
            extra_json TEXT,
            is_primary_update INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS reading_sessions (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            started_at TEXT NOT NULL,
            ended_at TEXT NOT NULL,
            duration_secs INTEGER NOT NULL,
            notes TEXT,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
        );
        CREATE TABLE IF NOT EXISTS game_routes (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            character_id TEXT,
            route_name TEXT NOT NULL,
            ending_type TEXT NOT NULL DEFAULT 'good',
            status TEXT NOT NULL DEFAULT 'unlocked',
            sort_order INTEGER NOT NULL DEFAULT 0,
            notes TEXT,
            save_file_path TEXT,
            save_slot_id TEXT,
            save_name TEXT,
            save_checkpoint_type TEXT,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE,
            FOREIGN KEY (character_id) REFERENCES game_characters(id) ON DELETE SET NULL
        );
        CREATE TABLE IF NOT EXISTS game_route_choices (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            route_id TEXT,
            character_id TEXT,
            choice_text TEXT NOT NULL,
            choice_type TEXT NOT NULL DEFAULT 'good',
            consequence_notes TEXT,
            save_slot_id TEXT,
            sort_order INTEGER NOT NULL DEFAULT 0,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE,
            FOREIGN KEY (route_id) REFERENCES game_routes(id) ON DELETE CASCADE,
            FOREIGN KEY (character_id) REFERENCES game_characters(id) ON DELETE SET NULL
        );
        CREATE INDEX IF NOT EXISTS idx_choices_game_id ON game_route_choices(game_id);
        CREATE INDEX IF NOT EXISTS idx_choices_route_id ON game_route_choices(route_id);
        CREATE TABLE IF NOT EXISTS reading_goals (
            date TEXT PRIMARY KEY,
            target_secs INTEGER NOT NULL DEFAULT 1800,
            achieved_secs INTEGER NOT NULL DEFAULT 0,
            completed INTEGER NOT NULL DEFAULT 0
        );
        CREATE TABLE IF NOT EXISTS game_characters (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            vndb_id TEXT,
            name TEXT NOT NULL,
            original_name TEXT,
            role TEXT NOT NULL DEFAULT 'main',
            voice_actor TEXT,
            description TEXT,
            image_url TEXT,
            blood_type TEXT,
            height INTEGER,
            spoiler_level INTEGER NOT NULL DEFAULT 0,
            notes TEXT,
            sort_order INTEGER NOT NULL DEFAULT 0,
            aliases TEXT,
            revealed_name TEXT,
            is_met INTEGER NOT NULL DEFAULT 0,
            user_notes TEXT,
            source_aliases TEXT,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_chars_game_id ON game_characters(game_id);

        CREATE TABLE IF NOT EXISTS game_art (
            id TEXT PRIMARY KEY,
            game_id TEXT NOT NULL,
            file_path TEXT NOT NULL,
            file_name TEXT NOT NULL,
            folder TEXT NOT NULL DEFAULT '',
            category TEXT NOT NULL DEFAULT 'other',
            character_id TEXT,
            spoiler_level INTEGER NOT NULL DEFAULT 0,
            is_favorite INTEGER NOT NULL DEFAULT 0,
            is_unlocked INTEGER NOT NULL DEFAULT 1,
            width INTEGER,
            height INTEGER,
            file_size_bytes INTEGER,
            palette_json TEXT,
            user_notes TEXT,
            source TEXT NOT NULL DEFAULT 'local',
            created_at TEXT NOT NULL,
            FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE,
            FOREIGN KEY (character_id) REFERENCES game_characters(id) ON DELETE SET NULL
        );
        CREATE INDEX IF NOT EXISTS idx_art_game_lookup ON game_art(game_id, category);
        CREATE INDEX IF NOT EXISTS idx_art_char_id ON game_art(character_id);
        CREATE INDEX IF NOT EXISTS idx_art_fav ON game_art(game_id, is_favorite);
        "
    )?;

    migrate_schema(&conn)?;
    ensure_column(&conn, "updates", "source", "TEXT")?;
    ensure_column(&conn, "updates", "url", "TEXT")?;
    ensure_column(&conn, "updates", "detected_at", "TEXT")?;

    // Ensure foreign keys stay on for this connection
    conn.pragma_update(None, "foreign_keys", true)?;

    let _ = dedupe_game_art(&conn, None);

    Ok(conn)
}

pub fn set_setting(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value = ?2",
        params![key, value],
    )?;
    Ok(())
}

pub fn get_setting(conn: &Connection, key: &str) -> Result<Option<String>> {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .optional()
}

pub fn delete_setting(conn: &Connection, key: &str) -> Result<()> {
    conn.execute("DELETE FROM settings WHERE key = ?1", params![key]).map(drop)
}

fn get_tags_for_game(conn: &Connection, game_id: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT t.name FROM tags t
         INNER JOIN game_tags gt ON gt.tag_id = t.id
         WHERE gt.game_id = ?1
         ORDER BY t.name",
    )?;
    let tags = stmt
        .query_map(params![game_id], |row| row.get(0))?
        .collect::<Result<Vec<String>>>()?;
    Ok(tags)
}

fn set_tags_for_game(conn: &Connection, game_id: &str, tags: &[String]) -> Result<()> {
    conn.execute("DELETE FROM game_tags WHERE game_id = ?1", params![game_id])?;
    for name in tags {
        let name = name.trim();
        if name.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO tags (name) VALUES (?1) ON CONFLICT(name) DO NOTHING",
            params![name],
        )?;
        let tag_id: i64 = conn.query_row(
            "SELECT id FROM tags WHERE name = ?1",
            params![name],
            |row| row.get(0),
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO game_tags (game_id, tag_id) VALUES (?1, ?2)",
            params![game_id, tag_id],
        )?;
    }
    Ok(())
}

pub fn add_game(conn: &Connection, game: &Game) -> Result<()> {
    conn.execute(
        "INSERT INTO games (
            id, title, path, engine, cover_image, vndb_id, status, dev_status, rating, notes,
            date_added, last_played, play_time_secs, version, itch_url, patreon_url, vndb_rating, vndb_description,
            developer, publishers, vndb_length, vndb_relations, sandboxed,
            managed_install, block_network, renpy_sdk, override_annoyances, a11y_tts, a11y_fonts, a11y_translate, auto_extract_art, auto_extract_music,
            pinned_runtime, last_update_check_at, tweaks, keep_old_versions, route_tracking_mode, missing_build, last_sdk
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30, ?31, ?32, ?33, ?34, ?35, ?36, ?37, ?38, ?39)",
        params![
            game.id,
            game.title,
            game.path,
            game.engine,
            game.cover_image,
            game.vndb_id,
            game.status,
            game.dev_status,
            game.rating,
            game.notes,
            game.date_added,
            game.last_played,
            game.play_time_secs,
            game.version,
            game.itch_url,
            game.patreon_url,
            game.vndb_rating,
            game.vndb_description,
            game.developer,
            game.publishers,
            game.vndb_length,
            game.vndb_relations,
            if game.sandboxed { 1 } else { 0 },
            if game.managed_install { 1 } else { 0 },
            if game.block_network { 1 } else { 0 },
            game.renpy_sdk,
            if game.override_annoyances { 1 } else { 0 },
            if game.a11y_tts { 1 } else { 0 },
            if game.a11y_fonts { 1 } else { 0 },
            if game.a11y_translate { 1 } else { 0 },
            if game.auto_extract_art { 1 } else { 0 },
            if game.auto_extract_music { 1 } else { 0 },
            game.pinned_runtime,
            game.last_update_check_at,
            game.tweaks,
            game.keep_old_versions.as_deref().unwrap_or("ask"),
            game.route_tracking_mode,
            game.missing_build,
            game.last_sdk,
        ],
    )?;
    if !game.tags.is_empty() {
        set_tags_for_game(conn, &game.id, &game.tags)?;
    }
    Ok(())
}

pub fn add_tag_to_game(conn: &Connection, game_id: &str, tag: &str) -> Result<()> {
    let name = tag.trim();
    if name.is_empty() {
        return Ok(());
    }
    conn.execute(
        "INSERT INTO tags (name) VALUES (?1) ON CONFLICT(name) DO NOTHING",
        params![name],
    )?;
    let tag_id: i64 = conn.query_row(
        "SELECT id FROM tags WHERE name = ?1",
        params![name],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT OR IGNORE INTO game_tags (game_id, tag_id) VALUES (?1, ?2)",
        params![game_id, tag_id],
    )?;
    Ok(())
}

pub fn update_game_full(conn: &Connection, game: &Game) -> Result<()> {
    conn.execute(
        "UPDATE games SET
            title = ?2, path = ?3, engine = ?4, cover_image = ?5, vndb_id = ?6,
            status = ?7, dev_status = ?8, rating = ?9, notes = ?10,
            date_added = ?11, last_played = ?12, play_time_secs = ?13, version = ?14,
            itch_url = ?15, patreon_url = ?16, vndb_rating = ?17, vndb_description = ?18,
            developer = ?19, publishers = ?20, vndb_length = ?21, vndb_relations = ?22,
            sandboxed = ?23,
            managed_install = ?24, block_network = ?25, renpy_sdk = ?26,
            override_annoyances = ?27, a11y_tts = ?28, a11y_fonts = ?29, a11y_translate = ?30, auto_extract_art = ?31, auto_extract_music = ?32,
            pinned_runtime = ?33, last_update_check_at = ?34, tweaks = ?35, keep_old_versions = ?36, route_tracking_mode = ?37, missing_build = ?38, last_sdk = ?39
         WHERE id = ?1",
        params![
            game.id,
            game.title,
            game.path,
            game.engine,
            game.cover_image,
            game.vndb_id,
            game.status,
            game.dev_status,
            game.rating,
            game.notes,
            game.date_added,
            game.last_played,
            game.play_time_secs,
            game.version,
            game.itch_url,
            game.patreon_url,
            game.vndb_rating,
            game.vndb_description,
            game.developer,
            game.publishers,
            game.vndb_length,
            game.vndb_relations,
            if game.sandboxed { 1 } else { 0 },
            if game.managed_install { 1 } else { 0 },
            if game.block_network { 1 } else { 0 },
            game.renpy_sdk,
            if game.override_annoyances { 1 } else { 0 },
            if game.a11y_tts { 1 } else { 0 },
            if game.a11y_fonts { 1 } else { 0 },
            if game.a11y_translate { 1 } else { 0 },
            if game.auto_extract_art { 1 } else { 0 },
            if game.auto_extract_music { 1 } else { 0 },
            game.pinned_runtime,
            game.last_update_check_at,
            game.tweaks,
            game.keep_old_versions.as_deref().unwrap_or("ask"),
            game.route_tracking_mode,
            game.missing_build,
            game.last_sdk,
        ],
    )?;
    set_tags_for_game(conn, &game.id, &game.tags)?;
    Ok(())
}

fn json_string(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        other => Some(other.to_string().trim_matches('"').to_string()),
    }
}

/// Apply partial update and return the updated game.
pub fn apply_game_update(conn: &Connection, update: &UpdateGame) -> Result<Option<Game>> {
    let mut game = match get_game(conn, &update.id)? {
        Some(g) => g,
        None => return Ok(None),
    };

    let f = &update.fields;
    if let Some(v) = f.get("title").and_then(|v| v.as_str()) {
        game.title = v.to_string();
    }
    if let Some(v) = f.get("engine").and_then(|v| v.as_str()) {
        game.engine = v.to_string();
    }
    if let Some(v) = f.get("path").and_then(|v| v.as_str()) {
        game.path = v.to_string();
    }
    if let Some(v) = f.get("cover_image") {
        game.cover_image = json_string(v);
    }
    if let Some(v) = f.get("vndb_id") {
        game.vndb_id = json_string(v);
    }
    if let Some(v) = f.get("status").and_then(|v| v.as_str()) {
        game.status = v.to_string();
    }
    if let Some(v) = f.get("dev_status").and_then(|v| v.as_str()) {
        game.dev_status = v.to_string();
    }
    if let Some(v) = f.get("rating") {
        game.rating = if v.is_null() {
            None
        } else {
            v.as_i64().map(|i| i as i32)
        };
    }
    if let Some(v) = f.get("notes") {
        game.notes = json_string(v);
    }
    if let Some(v) = f.get("last_played") {
        game.last_played = json_string(v);
    }
    if let Some(v) = f.get("play_time_secs").and_then(|v| v.as_i64()) {
        game.play_time_secs = v;
    }
    if let Some(v) = f.get("version") {
        game.version = json_string(v);
    }
    if let Some(v) = f.get("itch_url") {
        game.itch_url = json_string(v);
    }
    if let Some(v) = f.get("patreon_url") {
        game.patreon_url = json_string(v);
    }
    if let Some(v) = f.get("vndb_rating") {
        game.vndb_rating = if v.is_null() { None } else { v.as_f64() };
    }
    if let Some(v) = f.get("vndb_description") {
        game.vndb_description = json_string(v);
    }
    if let Some(v) = f.get("developer") {
        game.developer = json_string(v);
    }
    if let Some(v) = f.get("publishers") {
        game.publishers = json_string(v);
    }
    if let Some(v) = f.get("vndb_length") {
        game.vndb_length = json_string(v);
    }
    if let Some(v) = f.get("vndb_relations") {
        game.vndb_relations = json_string(v);
    }
    if let Some(v) = f.get("sandboxed") {
        game.sandboxed = match v {
            serde_json::Value::Bool(b) => *b,
            serde_json::Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
            serde_json::Value::String(s) => s == "1" || s.eq_ignore_ascii_case("true"),
            _ => false,
        };
    }
    fn as_bool(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::Bool(b) => *b,
            serde_json::Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
            serde_json::Value::String(s) => s == "1" || s.eq_ignore_ascii_case("true"),
            _ => false,
        }
    }
    if let Some(v) = f.get("managed_install") {
        game.managed_install = as_bool(v);
    }
    if let Some(v) = f.get("block_network") {
        game.block_network = as_bool(v);
    }
    if let Some(v) = f.get("renpy_sdk") {
        game.renpy_sdk = json_string(v);
    }
    if let Some(v) = f.get("override_annoyances") {
        game.override_annoyances = as_bool(v);
    }
    if let Some(v) = f.get("a11y_tts") {
        game.a11y_tts = as_bool(v);
    }
    if let Some(v) = f.get("a11y_fonts") {
        game.a11y_fonts = as_bool(v);
    }
    if let Some(v) = f.get("a11y_translate") {
        game.a11y_translate = as_bool(v);
    }
    if let Some(v) = f.get("auto_extract_art") {
        game.auto_extract_art = as_bool(v);
    }
    if let Some(v) = f.get("auto_extract_music") {
        game.auto_extract_music = as_bool(v);
    }
    if let Some(v) = f.get("pinned_runtime") {
        game.pinned_runtime = json_string(v);
    }
    if let Some(v) = f.get("last_update_check_at") {
        game.last_update_check_at = json_string(v);
    }
    if let Some(v) = f.get("tweaks") {
        game.tweaks = json_string(v);
    }
    if let Some(v) = f.get("keep_old_versions") {
        game.keep_old_versions = json_string(v);
    }
    if let Some(v) = f.get("route_tracking_mode") {
        game.route_tracking_mode = json_string(v);
    }
    if let Some(v) = f.get("tags") {
        if let Some(arr) = v.as_array() {
            game.tags = arr
                .iter()
                .filter_map(|t| t.as_str().map(|s| s.to_string()))
                .collect();
        }
    }

    update_game_full(conn, &game)?;
    get_game(conn, &update.id)
}

pub fn get_game(conn: &Connection, id: &str) -> Result<Option<Game>> {
    let mut game = conn
        .query_row(
            &format!("SELECT {} FROM games WHERE id = ?1", GAME_SELECT_COLS),
            params![id],
            map_game_row,
        )
        .optional()?;

    if let Some(ref mut g) = game {
        g.tags = get_tags_for_game(conn, &g.id)?;
    }
    Ok(game)
}

/// The title's files are there now.
pub fn clear_missing_build(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("UPDATE games SET missing_build = 0 WHERE id = ?1", [id])?;
    Ok(())
}

/// Keep what was pulled from a sync folder: in the library title it was pulled for, or as a new one.
/// Another title of the same name is left alone, because it can be another version or another game.
pub fn save_pulled_game(conn: &Connection, linked: Option<&str>, pulled: &Game) -> Result<Game> {
    let Some(mut existing) = linked.map(|id| get_game(conn, id)).transpose()?.flatten() else {
        add_game(conn, pulled)?;
        return Ok(pulled.clone());
    };
    existing.missing_build = pulled.missing_build;
    existing.path = pulled.path.clone();
    if existing.cover_image.is_none() {
        existing.cover_image = pulled.cover_image.clone();
    }
    if existing.notes.as_deref().unwrap_or_default().is_empty() {
        existing.notes = pulled.notes.clone();
    }
    update_game_full(conn, &existing)?;
    Ok(existing)
}

pub fn get_all_games(conn: &Connection) -> Result<Vec<Game>> {
    let mut stmt = conn.prepare(&format!("SELECT {} FROM games ORDER BY date_added DESC", GAME_SELECT_COLS))?;
    let game_iter = stmt.query_map([], map_game_row)?;

    let mut games = Vec::new();
    for game in game_iter {
        let mut g = game?;
        g.tags = get_tags_for_game(conn, &g.id)?;
        games.push(g);
    }
    Ok(games)
}

pub fn delete_game(conn: &Connection, id: &str) -> Result<()> {
    // Related tables first (FK cascade requires PRAGMA but we do explicit cleanup)
    conn.execute("DELETE FROM game_tags WHERE game_id = ?1", params![id])?;
    let _ = conn.execute("DELETE FROM saves WHERE game_id = ?1", params![id]);
    let _ = conn.execute("DELETE FROM updates WHERE game_id = ?1", params![id]);
    let _ = conn.execute("DELETE FROM shelf_list_games WHERE game_id = ?1", params![id]);
    let _ = conn.execute("DELETE FROM game_links WHERE game_id = ?1", params![id]);
    delete_setting(conn, &crate::sandbox::left_behind_key(id))?;
    conn.execute("DELETE FROM games WHERE id = ?1", params![id])?;
    Ok(())
}

/// Helper used by link_vndb to patch fields and persist.
pub fn update_game(conn: &Connection, game: &Game) -> Result<()> {
    update_game_full(conn, game)
}

pub fn set_last_update_check_at(conn: &Connection, game_id: &str, at: &str) -> Result<()> {
    conn.execute(
        "UPDATE games SET last_update_check_at = ?2 WHERE id = ?1",
        params![game_id, at],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectedUpdate {
    pub id: i64,
    pub game_id: String,
    pub version: Option<String>,
    pub notes: Option<String>,
    pub source: Option<String>,
    pub url: Option<String>,
    pub detected_at: Option<String>,
    pub status: String,
}

#[allow(clippy::too_many_arguments)]
pub fn record_update_with_status(
    conn: &Connection,
    game_id: &str,
    version: Option<&str>,
    notes: Option<&str>,
    source: Option<&str>,
    url: Option<&str>,
    detected_at: &str,
    status: &str,
) -> Result<i64> {
    conn.execute(
        "INSERT INTO updates (game_id, version, notes, source, url, detected_at, status) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![game_id, version, notes, source, url, detected_at, status],
    )?;
    Ok(conn.last_insert_rowid())
}

pub fn upsert_pending_update(
    conn: &Connection,
    game_id: &str,
    version: Option<&str>,
    notes: Option<&str>,
    source: Option<&str>,
    url: Option<&str>,
    detected_at: &str,
) -> Result<()> {
    let same_version = "game_id = ?1 AND LOWER(TRIM(COALESCE(version, ''))) = LOWER(TRIM(COALESCE(?2, '')))";
    // A version the reader dismissed stays dismissed. Periodic checks must not bring it back.
    let dismissed: bool = conn.query_row(
        &format!("SELECT EXISTS(SELECT 1 FROM updates WHERE {same_version} AND status = 'dismissed')"),
        params![game_id, version],
        |r| r.get(0),
    )?;
    if dismissed {
        return Ok(());
    }
    // Refresh an existing pending row for the same version instead of adding one per check.
    let refreshed = conn.execute(
        &format!("UPDATE updates SET notes = ?3, source = ?4, url = ?5 WHERE {same_version} AND status = 'pending'"),
        params![game_id, version, notes, source, url],
    )?;
    if refreshed > 0 {
        return Ok(());
    }
    // Supersede older pending updates for this game
    conn.execute(
        "UPDATE updates SET status = 'superseded' WHERE game_id = ?1 AND status = 'pending'",
        params![game_id],
    )?;
    record_update_with_status(conn, game_id, version, notes, source, url, detected_at, "pending")?;
    Ok(())
}

/// True when the reader skipped (dismissed) this version for this title.
pub fn is_update_skipped(conn: &Connection, game_id: &str, version: Option<&str>) -> Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM updates WHERE game_id = ?1 AND status = 'dismissed' AND LOWER(TRIM(COALESCE(version, ''))) = LOWER(TRIM(COALESCE(?2, ''))))",
        params![game_id, version],
        |r| r.get(0),
    )
}

pub fn resolve_installed_updates(conn: &Connection, game_id: &str, installed: Option<&str>) -> Result<()> {
    let Some(installed) = installed else { return Ok(()) };
    let mut query = conn.prepare(
        "SELECT id, version FROM updates WHERE game_id = ?1 AND status = 'pending' AND version IS NOT NULL",
    )?;
    let pending = query.query_map([game_id], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>>>()?;
    for (id, version) in pending {
        if crate::updates::versions_equal(installed, &version)
            || crate::updates::remote_is_newer(installed, &version)
        {
            conn.execute("UPDATE updates SET status = 'applied' WHERE id = ?1", [id])?;
        }
    }
    Ok(())
}

pub fn resolve_pending_updates(conn: &Connection, game_id: &str) -> Result<()> {
    conn.execute(
        "UPDATE updates SET status = 'applied' WHERE game_id = ?1 AND status = 'pending'",
        params![game_id],
    )?;
    Ok(())
}

pub fn dismiss_pending_updates(conn: &Connection, game_id: &str, _dismissed_at: &str) -> Result<()> {
    conn.execute(
        "UPDATE updates SET status = 'dismissed' WHERE game_id = ?1 AND status = 'pending'",
        params![game_id],
    )?;
    Ok(())
}

pub fn list_pending_updates(conn: &Connection) -> Result<Vec<DetectedUpdate>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, version, notes, source, url, detected_at, COALESCE(status, 'pending') FROM updates WHERE status = 'pending' ORDER BY id DESC",
    )?;
    let rows = stmt.query_map([], |row| {
        Ok(DetectedUpdate {
            id: row.get(0)?,
            game_id: row.get(1)?,
            version: row.get(2)?,
            notes: row.get(3)?,
            source: row.get(4)?,
            url: row.get(5)?,
            detected_at: row.get(6)?,
            status: row.get(7)?,
        })
    })?;
    rows.collect()
}

pub fn list_updates_for_game(conn: &Connection, game_id: &str) -> Result<Vec<DetectedUpdate>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, version, notes, source, url, detected_at, COALESCE(status, 'pending') FROM updates WHERE game_id = ?1 ORDER BY id DESC",
    )?;
    let rows = stmt.query_map(params![game_id], |row| {
        Ok(DetectedUpdate {
            id: row.get(0)?,
            game_id: row.get(1)?,
            version: row.get(2)?,
            notes: row.get(3)?,
            source: row.get(4)?,
            url: row.get(5)?,
            detected_at: row.get(6)?,
            status: row.get(7)?,
        })
    })?;
    rows.collect()
}

pub fn reconcile_noisy_pending(conn: &Connection) -> Result<()> {
    conn.execute(
        "UPDATE updates SET status = 'applied' WHERE status = 'pending' AND game_id IN (
            SELECT g.id FROM games g WHERE g.version IS NOT NULL AND (
                g.version = updates.version
                OR LOWER(TRIM(g.version, 'vV ')) = LOWER(TRIM(updates.version, 'vV '))
            )
        )",
        [],
    )?;
    conn.execute(
        "UPDATE updates SET status = 'dismissed' WHERE status = 'pending' AND (
            version = '5.744.266' OR version LIKE '%.744.266%' OR notes LIKE '%5.744.266%'
        )",
        [],
    )?;
    conn.execute(
        "UPDATE updates SET status = 'dismissed' WHERE status = 'pending' AND game_id IN (
            SELECT id FROM games WHERE version IS NULL OR TRIM(version) = ''
        )",
        [],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ShelfList {
    pub id: String,
    pub name: String,
    pub position: i64,
    pub created_at: String,
    pub game_ids: Vec<String>,
}

pub fn get_shelf_lists(conn: &Connection) -> Result<Vec<ShelfList>> {
    let mut stmt = conn.prepare("SELECT id, name, position, created_at FROM shelf_lists ORDER BY position ASC, created_at ASC")?;
    let list_rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut lists = Vec::new();
    for r in list_rows {
        let (id, name, position, created_at) = r?;
        let mut g_stmt = conn.prepare("SELECT game_id FROM shelf_list_games WHERE list_id = ?1 ORDER BY position ASC")?;
        let game_ids = g_stmt.query_map(params![id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<String>>>()?;
        lists.push(ShelfList {
            id,
            name,
            position,
            created_at,
            game_ids,
        });
    }
    Ok(lists)
}

pub fn get_shelf_list(conn: &Connection, id: &str) -> Result<Option<ShelfList>> {
    let mut stmt = conn.prepare("SELECT id, name, position, created_at FROM shelf_lists WHERE id = ?1")?;
    let mut rows = stmt.query(params![id])?;
    if let Some(row) = rows.next()? {
        let list_id: String = row.get(0)?;
        let name: String = row.get(1)?;
        let position: i64 = row.get(2)?;
        let created_at: String = row.get(3)?;
        let mut g_stmt = conn.prepare("SELECT game_id FROM shelf_list_games WHERE list_id = ?1 ORDER BY position ASC")?;
        let game_ids = g_stmt.query_map(params![list_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<String>>>()?;
        Ok(Some(ShelfList {
            id: list_id,
            name,
            position,
            created_at,
            game_ids,
        }))
    } else {
        Ok(None)
    }
}

pub fn create_shelf_list(conn: &Connection, name: &str) -> Result<ShelfList> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(rusqlite::Error::QueryReturnedNoRows);
    }
    let id = uuid::Uuid::new_v4().to_string();
    let now = chrono::Utc::now().to_rfc3339();
    let max_pos: i64 = conn.query_row("SELECT COALESCE(MAX(position), -1) FROM shelf_lists", [], |r| r.get(0)).unwrap_or(-1);
    let position = max_pos + 1;
    conn.execute(
        "INSERT INTO shelf_lists (id, name, position, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![id, trimmed, position, now],
    )?;
    Ok(ShelfList {
        id,
        name: trimmed.to_string(),
        position,
        created_at: now,
        game_ids: Vec::new(),
    })
}

pub fn rename_shelf_list(conn: &Connection, id: &str, name: &str) -> Result<Option<ShelfList>> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    conn.execute("UPDATE shelf_lists SET name = ?2 WHERE id = ?1", params![id, trimmed])?;
    get_shelf_list(conn, id)
}

pub fn delete_shelf_list(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM shelf_list_games WHERE list_id = ?1", params![id])?;
    conn.execute("DELETE FROM shelf_lists WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn add_games_to_shelf_list(conn: &Connection, list_id: &str, game_ids: &[String]) -> Result<Option<ShelfList>> {
    let max_pos: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), -1) FROM shelf_list_games WHERE list_id = ?1",
        params![list_id],
        |r| r.get(0),
    ).unwrap_or(-1);
    for (next_pos, gid) in (max_pos + 1..).zip(game_ids.iter()) {
        conn.execute(
            "INSERT OR IGNORE INTO shelf_list_games (list_id, game_id, position) VALUES (?1, ?2, ?3)",
            params![list_id, gid, next_pos],
        )?;
    }
    get_shelf_list(conn, list_id)
}

pub fn remove_games_from_shelf_list(conn: &Connection, list_id: &str, game_ids: &[String]) -> Result<Option<ShelfList>> {
    for gid in game_ids {
        conn.execute(
            "DELETE FROM shelf_list_games WHERE list_id = ?1 AND game_id = ?2",
            params![list_id, gid],
        )?;
    }
    get_shelf_list(conn, list_id)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameLink {
    pub id: String,
    pub game_id: String,
    pub provider: String,
    pub url: String,
    pub label: Option<String>,
    pub role: String,
    pub check_mode: String,
    pub extra_json: Option<String>,
    pub is_primary_update: bool,
}

pub fn infer_link_provider(url: &str) -> &'static str {
    let u = url.to_ascii_lowercase();
    if u.contains("itch.io") {
        "itch"
    } else if u.contains("github.com") {
        "github"
    } else if u.contains("patreon.com") {
        "patreon"
    } else if u.contains("subscribestar.adult") || u.contains("subscribestar.com") {
        "subscribestar"
    } else if u.contains("vndb.org") {
        "vndb"
    } else {
        "custom"
    }
}

pub fn default_check_mode_for_provider(provider: &str) -> &'static str {
    match provider {
        "itch" => "itch",
        "github" => "github",
        _ => "none",
    }
}

pub fn list_links_for_game(conn: &Connection, game_id: &str) -> Result<Vec<GameLink>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, provider, url, label, role, check_mode, extra_json, is_primary_update FROM game_links WHERE game_id = ?1 ORDER BY is_primary_update DESC, id ASC",
    )?;
    let rows = stmt.query_map(params![game_id], |row| {
        Ok(GameLink {
            id: row.get(0)?,
            game_id: row.get(1)?,
            provider: row.get(2)?,
            url: row.get(3)?,
            label: row.get(4)?,
            role: row.get(5)?,
            check_mode: row.get(6)?,
            extra_json: row.get(7)?,
            is_primary_update: row.get::<_, i64>(8)? != 0,
        })
    })?;
    rows.collect()
}

pub fn add_game_link(conn: &Connection, link: &GameLink) -> Result<GameLink> {
    if link.is_primary_update {
        conn.execute("UPDATE game_links SET is_primary_update = 0 WHERE game_id = ?1", params![link.game_id])?;
    }
    conn.execute(
        "INSERT INTO game_links (id, game_id, provider, url, label, role, check_mode, extra_json, is_primary_update)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            link.id,
            link.game_id,
            link.provider,
            link.url,
            link.label,
            link.role,
            link.check_mode,
            link.extra_json,
            if link.is_primary_update { 1 } else { 0 },
        ],
    )?;
    Ok(link.clone())
}

pub fn update_game_link(conn: &Connection, link: &GameLink) -> Result<GameLink> {
    if link.is_primary_update {
        conn.execute("UPDATE game_links SET is_primary_update = 0 WHERE game_id = ?1", params![link.game_id])?;
    }
    conn.execute(
        "UPDATE game_links SET provider = ?2, url = ?3, label = ?4, role = ?5, check_mode = ?6, extra_json = ?7, is_primary_update = ?8
         WHERE id = ?1",
        params![
            link.id,
            link.provider,
            link.url,
            link.label,
            link.role,
            link.check_mode,
            link.extra_json,
            if link.is_primary_update { 1 } else { 0 },
        ],
    )?;
    Ok(link.clone())
}

pub fn delete_game_link(conn: &Connection, link_id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_links WHERE id = ?1", params![link_id])?;
    Ok(())
}

pub fn primary_check_link(conn: &Connection, game_id: &str) -> Result<Option<GameLink>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, provider, url, label, role, check_mode, extra_json, is_primary_update FROM game_links
         WHERE game_id = ?1 AND check_mode != 'none' ORDER BY is_primary_update DESC, rowid LIMIT 1",
    )?;
    let mut rows = stmt.query(params![game_id])?;
    if let Some(row) = rows.next()? {
        Ok(Some(GameLink {
            id: row.get(0)?,
            game_id: row.get(1)?,
            provider: row.get(2)?,
            url: row.get(3)?,
            label: row.get(4)?,
            role: row.get(5)?,
            check_mode: row.get(6)?,
            extra_json: row.get(7)?,
            is_primary_update: row.get::<_, i64>(8)? != 0,
        }))
    } else {
        Ok(None)
    }
}

pub fn sync_legacy_urls_to_links(conn: &Connection, game: &Game) -> Result<()> {
    if let Some(ref itch) = game.itch_url {
        let trimmed = itch.trim();
        if !trimmed.is_empty() {
            let existing: i64 = conn.query_row(
                "SELECT COUNT(*) FROM game_links WHERE game_id = ?1 AND provider = 'itch' AND url = ?2",
                params![game.id, trimmed],
                |r| r.get(0),
            ).unwrap_or(0);
            if existing == 0 {
                let link = GameLink {
                    id: uuid::Uuid::new_v4().to_string(),
                    game_id: game.id.clone(),
                    provider: "itch".into(),
                    url: trimmed.to_string(),
                    label: Some("itch.io".into()),
                    role: "release".into(),
                    check_mode: "itch".into(),
                    extra_json: None,
                    is_primary_update: true,
                };
                let _ = add_game_link(conn, &link);
            }
        }
    }
    if let Some(ref patreon) = game.patreon_url {
        let trimmed = patreon.trim();
        if !trimmed.is_empty() {
            let existing: i64 = conn.query_row(
                "SELECT COUNT(*) FROM game_links WHERE game_id = ?1 AND provider = 'patreon' AND url = ?2",
                params![game.id, trimmed],
                |r| r.get(0),
            ).unwrap_or(0);
            if existing == 0 {
                let link = GameLink {
                    id: uuid::Uuid::new_v4().to_string(),
                    game_id: game.id.clone(),
                    provider: "patreon".into(),
                    url: trimmed.to_string(),
                    label: Some("Patreon".into()),
                    role: "creator".into(),
                    check_mode: "none".into(),
                    extra_json: None,
                    is_primary_update: false,
                };
                let _ = add_game_link(conn, &link);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Reading Sessions, Daily Goals & Habits
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingSession {
    pub id: String,
    pub game_id: String,
    pub started_at: String,
    pub ended_at: String,
    pub duration_secs: i64,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyReadingStat {
    pub date: String,
    pub total_secs: i64,
    pub session_count: i64,
}

pub fn log_reading_session(conn: &Connection, session: &ReadingSession) -> Result<()> {
    conn.execute(
        "INSERT INTO reading_sessions (id, game_id, started_at, ended_at, duration_secs, notes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            session.id,
            session.game_id,
            session.started_at,
            session.ended_at,
            session.duration_secs,
            session.notes,
        ],
    )?;
    Ok(())
}

pub fn list_reading_sessions(conn: &Connection, game_id: Option<&str>, limit: usize) -> Result<Vec<ReadingSession>> {
    let limit_val = if limit == 0 { 50 } else { limit } as i64;
    let mut stmt = if game_id.is_some() {
        conn.prepare(
            "SELECT id, game_id, started_at, ended_at, duration_secs, notes
             FROM reading_sessions
             WHERE game_id = ?1
             ORDER BY started_at DESC
             LIMIT ?2",
        )?
    } else {
        conn.prepare(
            "SELECT id, game_id, started_at, ended_at, duration_secs, notes
             FROM reading_sessions
             ORDER BY started_at DESC
             LIMIT ?1",
        )?
    };

    let mut sessions = Vec::new();
    if let Some(gid) = game_id {
        let rows = stmt.query_map(params![gid, limit_val], |row| {
            Ok(ReadingSession {
                id: row.get(0)?,
                game_id: row.get(1)?,
                started_at: row.get(2)?,
                ended_at: row.get(3)?,
                duration_secs: row.get(4)?,
                notes: row.get(5)?,
            })
        })?;
        for r in rows {
            sessions.push(r?);
        }
    } else {
        let rows = stmt.query_map(params![limit_val], |row| {
            Ok(ReadingSession {
                id: row.get(0)?,
                game_id: row.get(1)?,
                started_at: row.get(2)?,
                ended_at: row.get(3)?,
                duration_secs: row.get(4)?,
                notes: row.get(5)?,
            })
        })?;
        for r in rows {
            sessions.push(r?);
        }
    }
    Ok(sessions)
}

pub fn get_reading_session(conn: &Connection, id: &str) -> Result<Option<ReadingSession>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, started_at, ended_at, duration_secs, notes
         FROM reading_sessions
         WHERE id = ?1",
    )?;
    let mut rows = stmt.query(params![id])?;
    if let Some(row) = rows.next()? {
        Ok(Some(ReadingSession {
            id: row.get(0)?,
            game_id: row.get(1)?,
            started_at: row.get(2)?,
            ended_at: row.get(3)?,
            duration_secs: row.get(4)?,
            notes: row.get(5)?,
        }))
    } else {
        Ok(None)
    }
}

pub fn get_daily_reading_stats(conn: &Connection, days: i64) -> Result<Vec<DailyReadingStat>> {
    let lookback = if days <= 0 { 90 } else { days };
    let mut stmt = conn.prepare(
        "SELECT coalesce(strftime('%Y-%m-%d', started_at, 'localtime'), substr(started_at, 1, 10)) as day, SUM(duration_secs), COUNT(*)
         FROM reading_sessions
         WHERE started_at >= datetime('now', '-' || ?1 || ' days')
         GROUP BY day
         ORDER BY day ASC",
    )?;

    let rows = stmt.query_map(params![lookback], |row| {
        Ok(DailyReadingStat {
            date: row.get(0)?,
            total_secs: row.get::<_, Option<i64>>(1)?.unwrap_or(0),
            session_count: row.get(2)?,
        })
    })?;

    let mut stats = Vec::new();
    for r in rows {
        stats.push(r?);
    }
    Ok(stats)
}

pub fn delete_reading_session(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM reading_sessions WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn update_reading_session(conn: &Connection, id: &str, duration_secs: i64, notes: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE reading_sessions SET duration_secs = ?1, notes = ?2 WHERE id = ?3",
        params![duration_secs, notes, id],
    )?;
    Ok(())
}

/// Extend an in-progress session row as play continues.
pub fn extend_reading_session(conn: &Connection, id: &str, ended_at: &str, duration_secs: i64) -> Result<usize> {
    conn.execute(
        "UPDATE reading_sessions SET ended_at = ?1, duration_secs = ?2 WHERE id = ?3",
        params![ended_at, duration_secs, id],
    )
}

pub fn update_reading_session_notes(conn: &Connection, id: &str, notes: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE reading_sessions SET notes = ?1 WHERE id = ?2",
        params![notes, id],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Route & Ending Progress Checklist & Choices
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameRoute {
    pub id: String,
    pub game_id: String,
    pub character_id: Option<String>,
    pub route_name: String,
    pub ending_type: String,
    pub status: String,
    pub sort_order: i64,
    pub notes: Option<String>,
    pub save_file_path: Option<String>,
    pub save_slot_id: Option<String>,
    pub save_name: Option<String>,
    pub save_checkpoint_type: Option<String>,
    /// Reader-marked spoiler: hidden in the Routes view until reached or revealed.
    #[serde(default)]
    pub is_spoiler: bool,
    /// The script-scan route this was added from, so progress read from the game can find it.
    #[serde(default)]
    pub script_key: Option<String>,
}

pub fn list_game_routes(conn: &Connection, game_id: &str) -> Result<Vec<GameRoute>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, character_id, route_name, ending_type, status, sort_order, notes,
                save_file_path, save_slot_id, save_name, save_checkpoint_type, COALESCE(is_spoiler, 0), script_key
         FROM game_routes
         WHERE game_id = ?1
         ORDER BY sort_order ASC, route_name ASC",
    )?;

    let rows = stmt.query_map(params![game_id], |row| {
        Ok(GameRoute {
            id: row.get(0)?,
            game_id: row.get(1)?,
            character_id: row.get(2)?,
            route_name: row.get(3)?,
            ending_type: row.get(4)?,
            status: row.get(5)?,
            sort_order: row.get(6)?,
            notes: row.get(7)?,
            save_file_path: row.get(8)?,
            save_slot_id: row.get(9)?,
            save_name: row.get(10)?,
            save_checkpoint_type: row.get(11)?,
            is_spoiler: row.get::<_, i64>(12)? != 0,
            script_key: row.get(13)?,
        })
    })?;

    let mut routes = Vec::new();
    for r in rows {
        routes.push(r?);
    }
    Ok(routes)
}

pub fn upsert_game_route(conn: &Connection, route: &GameRoute) -> Result<()> {
    conn.execute(
        "INSERT INTO game_routes (
            id, game_id, character_id, route_name, ending_type, status, sort_order, notes,
            save_file_path, save_slot_id, save_name, save_checkpoint_type, is_spoiler, script_key
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
         ON CONFLICT(id) DO UPDATE SET
            character_id = excluded.character_id,
            route_name = excluded.route_name,
            ending_type = excluded.ending_type,
            status = excluded.status,
            sort_order = excluded.sort_order,
            notes = excluded.notes,
            save_file_path = excluded.save_file_path,
            save_slot_id = excluded.save_slot_id,
            save_name = excluded.save_name,
            save_checkpoint_type = excluded.save_checkpoint_type,
            is_spoiler = excluded.is_spoiler,
            script_key = excluded.script_key",
        params![
            route.id,
            route.game_id,
            route.character_id,
            route.route_name,
            route.ending_type,
            route.status,
            route.sort_order,
            route.notes,
            route.save_file_path,
            route.save_slot_id,
            route.save_name,
            route.save_checkpoint_type,
            route.is_spoiler as i64,
            route.script_key,
        ],
    )?;
    Ok(())
}

pub fn delete_game_route(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_routes WHERE id = ?1", params![id])?;
    Ok(())
}

/// What a route reset removed, so it can be put back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteSnapshot {
    pub routes: Vec<GameRoute>,
    pub choices: Vec<GameRouteChoice>,
}

/// Remove every route and decision the reader tracked for one game, in one transaction.
/// Only the reader's own tracking is touched: game files, saves and the script-based choice
/// guide stay as they are. Returns what was removed.
pub fn clear_game_routes(conn: &Connection, game_id: &str) -> Result<RouteSnapshot> {
    let tx = conn.unchecked_transaction()?;
    let snapshot = RouteSnapshot {
        routes: list_game_routes(&tx, game_id)?,
        choices: list_game_route_choices(&tx, game_id)?,
    };
    tx.execute("DELETE FROM game_route_choices WHERE game_id = ?1", params![game_id])?;
    tx.execute("DELETE FROM game_routes WHERE game_id = ?1", params![game_id])?;
    tx.commit()?;
    Ok(snapshot)
}

/// Store several routes and decisions for one game all-or-nothing (a scan, a route per
/// character, or undoing a reset). Rows for any other game are refused.
pub fn save_game_routes_batch(conn: &Connection, game_id: &str, snapshot: &RouteSnapshot) -> Result<()> {
    let tx = conn.unchecked_transaction()?;
    for r in &snapshot.routes {
        if r.game_id != game_id {
            return Err(rusqlite::Error::InvalidParameterName(format!("route {} belongs to another game", r.id)));
        }
        upsert_game_route(&tx, r)?;
    }
    for c in &snapshot.choices {
        if c.game_id != game_id {
            return Err(rusqlite::Error::InvalidParameterName(format!("decision {} belongs to another game", c.id)));
        }
        upsert_game_route_choice(&tx, c)?;
    }
    tx.commit()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameRouteChoice {
    pub id: String,
    pub game_id: String,
    pub route_id: Option<String>,
    pub character_id: Option<String>,
    pub choice_text: String,
    pub choice_type: String, // 'good', 'bad', 'neutral', 'route_lock'
    pub consequence_notes: Option<String>,
    pub save_slot_id: Option<String>,
    pub sort_order: i64,
}

pub fn list_game_route_choices(conn: &Connection, game_id: &str) -> Result<Vec<GameRouteChoice>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, route_id, character_id, choice_text, choice_type,
                consequence_notes, save_slot_id, sort_order
         FROM game_route_choices
         WHERE game_id = ?1
         ORDER BY sort_order ASC, id ASC",
    )?;

    let rows = stmt.query_map(params![game_id], |row| {
        Ok(GameRouteChoice {
            id: row.get(0)?,
            game_id: row.get(1)?,
            route_id: row.get(2)?,
            character_id: row.get(3)?,
            choice_text: row.get(4)?,
            choice_type: row.get(5)?,
            consequence_notes: row.get(6)?,
            save_slot_id: row.get(7)?,
            sort_order: row.get(8)?,
        })
    })?;

    let mut choices = Vec::new();
    for r in rows {
        choices.push(r?);
    }
    Ok(choices)
}

pub fn upsert_game_route_choice(conn: &Connection, choice: &GameRouteChoice) -> Result<()> {
    conn.execute(
        "INSERT INTO game_route_choices (
            id, game_id, route_id, character_id, choice_text, choice_type,
            consequence_notes, save_slot_id, sort_order
         )
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(id) DO UPDATE SET
            route_id = excluded.route_id,
            character_id = excluded.character_id,
            choice_text = excluded.choice_text,
            choice_type = excluded.choice_type,
            consequence_notes = excluded.consequence_notes,
            save_slot_id = excluded.save_slot_id,
            sort_order = excluded.sort_order",
        params![
            choice.id,
            choice.game_id,
            choice.route_id,
            choice.character_id,
            choice.choice_text,
            choice.choice_type,
            choice.consequence_notes,
            choice.save_slot_id,
            choice.sort_order,
        ],
    )?;
    Ok(())
}

pub fn delete_game_route_choice(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_route_choices WHERE id = ?1", params![id])?;
    Ok(())
}

/// Set or clear (`None` = default) how the Routes view hides spoilers for a game.
pub fn set_game_route_spoiler_policy(conn: &Connection, game_id: &str, policy: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE games SET route_spoiler_policy = ?1 WHERE id = ?2",
        params![policy, game_id],
    )?;
    Ok(())
}

/// Set or clear (`None`) the reader's manual typical length. Written on its own so a
/// full-row game update can never clobber it.
pub fn set_game_length_override(conn: &Connection, game_id: &str, minutes: Option<i64>) -> Result<()> {
    conn.execute(
        "UPDATE games SET length_override_minutes = ?1 WHERE id = ?2",
        params![minutes, game_id],
    )?;
    Ok(())
}

/// Set or clear (`None`) the story time credited on top of tracked play time.
pub fn set_game_progress_offset(conn: &Connection, game_id: &str, minutes: Option<f64>) -> Result<()> {
    conn.execute(
        "UPDATE games SET progress_offset_minutes = ?1 WHERE id = ?2",
        params![minutes, game_id],
    )?;
    Ok(())
}

/// Store or clear the script-derived length estimate.
pub fn set_game_script_length(
    conn: &Connection,
    game_id: &str,
    estimate: Option<(i64, i64)>, // (minutes, word count)
) -> Result<()> {
    conn.execute(
        "UPDATE games SET script_length_minutes = ?1, script_word_count = ?2 WHERE id = ?3",
        params![estimate.map(|e| e.0), estimate.map(|e| e.1), game_id],
    )?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Character Dossier & Cast List (X-Ray Lite)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameCharacter {
    pub id: String,
    pub game_id: String,
    pub vndb_id: Option<String>,
    pub name: String,
    pub original_name: Option<String>,
    pub role: String, // protagonist, main, side, appears
    pub voice_actor: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub blood_type: Option<String>,
    pub height: Option<i32>,
    pub spoiler_level: i32, // 0 = none, 1 = minor, 2 = major
    pub notes: Option<String>,
    pub sort_order: i64,
    pub aliases: Option<String>,
    pub revealed_name: Option<String>,
    pub is_met: bool,
    pub user_notes: Option<String>,
    #[serde(default)]
    pub pinned_save_id: Option<String>,
}

pub fn list_game_characters(conn: &Connection, game_id: &str) -> Result<Vec<GameCharacter>> {
    let mut stmt = conn.prepare(
        "SELECT id, game_id, vndb_id, name, original_name, role, voice_actor, description,
                image_url, blood_type, height, spoiler_level, notes, sort_order,
                aliases, revealed_name, is_met, user_notes, pinned_save_id
         FROM game_characters
         WHERE game_id = ?1
         ORDER BY sort_order ASC, name ASC",
    )?;

    let rows = stmt.query_map(params![game_id], |row| {
        let is_met_int: i32 = row.get(16)?;
        Ok(GameCharacter {
            id: row.get(0)?,
            game_id: row.get(1)?,
            vndb_id: row.get(2)?,
            name: row.get(3)?,
            original_name: row.get(4)?,
            role: row.get(5)?,
            voice_actor: row.get(6)?,
            description: row.get(7)?,
            image_url: row.get(8)?,
            blood_type: row.get(9)?,
            height: row.get(10)?,
            spoiler_level: row.get(11)?,
            notes: row.get(12)?,
            sort_order: row.get(13)?,
            aliases: row.get(14)?,
            revealed_name: row.get(15)?,
            is_met: is_met_int != 0,
            user_notes: row.get(17)?,
            pinned_save_id: row.get(18)?,
        })
    })?;

    let mut chars = Vec::new();
    for r in rows {
        chars.push(r?);
    }
    Ok(chars)
}

/// Comma-separated alias list → trimmed, non-empty entries.
fn split_aliases(list: Option<&str>) -> Vec<String> {
    list.unwrap_or("").split(',').map(|a| a.trim().to_string()).filter(|a| !a.is_empty()).collect()
}

/// Add what the reader wrote elsewhere to a note, unless it is there already.
fn add_note(notes: &mut Option<String>, more: Option<&str>) {
    let Some(more) = more.filter(|more| !more.trim().is_empty()) else { return };
    match notes.as_mut().filter(|notes| !notes.trim().is_empty()) {
        Some(notes) if format!("\n\n{notes}\n\n").contains(&format!("\n\n{more}\n\n")) => {}
        Some(notes) => notes.push_str(&format!("\n\n{more}")),
        None => *notes = Some(more.to_owned()),
    }
}

pub fn save_game_characters(conn: &Connection, game_id: &str, characters: &[GameCharacter]) -> Result<()> {
    save_cast_with_redirects(conn, game_id, characters, &Default::default(), false)
}

/// Replace the cast by `characters`. Someone who is no longer in it leaves what the reader added
/// (notes, a pinned save, marks, names, links to routes) to the entry that takes their place: the
/// one `redirects` names, or else the one that is clearly the same person. Without such an entry
/// they stay, if the reader added anything.
pub fn save_cast_with_redirects(
    conn: &Connection,
    game_id: &str,
    characters: &[GameCharacter],
    redirects: &std::collections::HashMap<String, String>,
    verified_dialogue: bool,
) -> Result<()> {
    // Preserve existing user_notes, is_met, and the aliases the reader added across
    // re-scans / syncs. Aliases the previous scan produced are replaced by this scan's.
    struct Saved {
        is_met: bool,
        user_notes: Option<String>,
        user_aliases: Vec<String>,
        /// Anything only the reader could have added.
        by_reader: bool,
    }
    let mut existing_user_data: std::collections::HashMap<String, std::rc::Rc<Saved>> = std::collections::HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, name, vndb_id, is_met, user_notes, aliases, source_aliases,
                    pinned_save_id IS NOT NULL OR met_override IS NOT NULL
                    OR EXISTS (SELECT 1 FROM game_routes WHERE character_id = game_characters.id)
                    OR EXISTS (SELECT 1 FROM game_route_choices WHERE character_id = game_characters.id)
             FROM game_characters WHERE game_id = ?1",
        )?;
        let rows = stmt.query_map(params![game_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, i64>(3)? != 0,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, bool>(7)?,
            ))
        })?;
        for r in rows {
            let (id, name, vndb_id, is_met, user_notes, aliases, source, linked) = r?;
            let all = split_aliases(aliases.as_deref());
            let user_aliases = match source {
                Some(src) => {
                    let src: Vec<String> = split_aliases(Some(&src)).into_iter().map(|a| a.to_lowercase()).collect();
                    all.into_iter().filter(|a| !src.contains(&a.to_lowercase())).collect()
                }
                // Rows saved before sources were recorded: a local scan's aliases came from
                // the scan; anything else (VNDB, hand-made) keeps them all, as before.
                None if vndb_id.is_none() && id.contains("-local-") => Vec::new(),
                None => all,
            };
            let by_reader = linked || !user_aliases.is_empty() || user_notes.as_deref().is_some_and(|n| !n.trim().is_empty());
            let saved = std::rc::Rc::new(Saved { is_met, user_notes, user_aliases, by_reader });
            existing_user_data.insert(name.to_lowercase(), saved.clone());
            existing_user_data.insert(id, saved);
        }
    }

    // Upsert, then drop only the rows that are really gone. Deleting everything first
    // would fire ON DELETE SET NULL and silently unlink routes, choices and art from
    // their characters on every re-scan / VNDB sync.
    let tx = conn.unchecked_transaction()?;
    let keep_ids: std::collections::HashSet<&str> = characters.iter().map(|c| c.id.as_str()).collect();
    // Each one that isn't in the new cast, and who takes their place.
    let stale: Vec<(String, Option<String>)> = list_game_characters(&tx, game_id)?
        .into_iter()
        .filter(|old| !keep_ids.contains(old.id.as_str()))
        .map(|old| {
            let named = redirects.get(&old.id).filter(|id| keep_ids.contains(id.as_str())).cloned();
            let target = named.or_else(|| crate::cast::successor(&old, characters).map(|c| c.id.clone()));
            (old.id, target)
        })
        .collect();
    for (idx, c) in characters.iter().enumerate() {
        let saved = existing_user_data.get(&c.id).or_else(|| existing_user_data.get(&c.name.to_lowercase()));
        let (mut saved_met, saved_notes) = saved.map_or((false, None), |s| (s.is_met, s.user_notes.clone()));

        let mut notes = saved_notes;
        add_note(&mut notes, c.user_notes.as_deref());
        let mut aliases = saved.map(|s| s.user_aliases.clone()).unwrap_or_default();
        for (id, _) in stale.iter().filter(|(_, target)| target.as_ref() == Some(&c.id)) {
            if let Some(extra) = existing_user_data.get(id) {
                saved_met |= extra.is_met && redirects.contains_key(id);
                aliases.extend(extra.user_aliases.iter().cloned());
                add_note(&mut notes, extra.user_notes.as_deref());
            }
        }

        // Replace unverified legacy matches once. Preserve later confirmed
        // encounters as older dialogue rolls out of the save history.
        let verify = verified_dialogue && crate::cast::is_local_scan(c);
        if verify {
            saved_met = false;
        }
        let final_met = c.role == "protagonist" || c.is_met || saved_met;
        let final_notes = notes;
        // This scan's aliases plus the ones the reader added; ones only an older scan
        // produced are dropped.
        let mut alias_list = split_aliases(c.aliases.as_deref());
        for a in aliases {
            if !a.eq_ignore_ascii_case(&c.name) && !alias_list.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                alias_list.push(a);
            }
        }
        let final_aliases = (!alias_list.is_empty()).then(|| alias_list.join(", "));

        tx.execute(
            "INSERT INTO game_characters (id, game_id, vndb_id, name, original_name, role, voice_actor,
                                         description, image_url, blood_type, height, spoiler_level, notes, sort_order,
                                         aliases, revealed_name, is_met, user_notes, source_aliases, legacy_met, dialogue_verified)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, CASE WHEN ?20 THEN ?17 END, ?20)
             ON CONFLICT(id) DO UPDATE SET
                source_aliases = excluded.source_aliases,
                game_id = excluded.game_id, vndb_id = excluded.vndb_id, name = excluded.name,
                original_name = excluded.original_name, role = excluded.role,
                voice_actor = excluded.voice_actor, description = excluded.description,
                image_url = excluded.image_url, blood_type = excluded.blood_type,
                height = excluded.height, spoiler_level = excluded.spoiler_level,
                notes = excluded.notes, sort_order = excluded.sort_order,
                aliases = excluded.aliases, revealed_name = excluded.revealed_name,
                legacy_met = CASE WHEN ?20 THEN coalesce(legacy_met, is_met) ELSE legacy_met END,
                dialogue_verified = max(dialogue_verified, ?20),
                is_met = coalesce(met_override, CASE WHEN ?20 AND dialogue_verified = 1
                    THEN max(is_met, excluded.is_met) ELSE excluded.is_met END),
                user_notes = excluded.user_notes",
            params![
                c.id,
                game_id,
                c.vndb_id,
                c.name,
                c.original_name,
                c.role,
                c.voice_actor,
                c.description,
                c.image_url,
                c.blood_type,
                c.height,
                c.spoiler_level,
                c.notes,
                if c.sort_order == 0 { idx as i64 } else { c.sort_order },
                final_aliases,
                c.revealed_name,
                if final_met { 1 } else { 0 },
                final_notes,
                // Empty (not NULL) when the scan found none: NULL means "saved before sources
                // were recorded".
                c.aliases.clone().unwrap_or_default(),
                verify,
            ],
        )?;
    }
    // Targets now exist, so transfer references before ON DELETE SET NULL can fire.
    for (id, target) in &stale {
        if target.is_none() && existing_user_data.get(id).is_some_and(|old| old.by_reader) {
            continue;
        }
        if let Some(target) = target {
            tx.execute(
                "UPDATE game_characters SET
                    pinned_save_id = coalesce(game_characters.pinned_save_id, old.pinned_save_id),
                    met_override = coalesce(game_characters.met_override, old.met_override),
                    is_met = coalesce(game_characters.met_override, old.met_override, game_characters.is_met)
                 FROM (SELECT pinned_save_id, met_override FROM game_characters WHERE id = ?2) AS old
                 WHERE id = ?1",
                params![target, id],
            )?;
            for table in ["game_routes", "game_route_choices", "game_art"] {
                tx.execute(&format!("UPDATE {table} SET character_id = ?1 WHERE character_id = ?2"), params![target, id])?;
            }
        }
        tx.execute("DELETE FROM game_characters WHERE id = ?1", params![id])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn upsert_game_character(conn: &Connection, c: &GameCharacter) -> Result<()> {
    conn.execute(
        "INSERT INTO game_characters (id, game_id, vndb_id, name, original_name, role, voice_actor,
                                     description, image_url, blood_type, height, spoiler_level, notes, sort_order,
                                     aliases, revealed_name, is_met, user_notes)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name,
            original_name = excluded.original_name,
            role = excluded.role,
            voice_actor = excluded.voice_actor,
            description = excluded.description,
            image_url = excluded.image_url,
            blood_type = excluded.blood_type,
            height = excluded.height,
            spoiler_level = excluded.spoiler_level,
            notes = excluded.notes,
            sort_order = excluded.sort_order,
            aliases = excluded.aliases,
            revealed_name = excluded.revealed_name,
            met_override = CASE WHEN is_met != excluded.is_met THEN excluded.is_met ELSE met_override END,
            is_met = excluded.is_met,
            user_notes = excluded.user_notes",
        params![
            c.id,
            c.game_id,
            c.vndb_id,
            c.name,
            c.original_name,
            c.role,
            c.voice_actor,
            c.description,
            c.image_url,
            c.blood_type,
            c.height,
            c.spoiler_level,
            c.notes,
            c.sort_order,
            c.aliases,
            c.revealed_name,
            if c.is_met { 1 } else { 0 },
            c.user_notes,
        ],
    )?;
    Ok(())
}

pub fn update_character_user_notes(conn: &Connection, id: &str, user_notes: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE game_characters SET user_notes = ?1 WHERE id = ?2",
        params![user_notes, id],
    )?;
    Ok(())
}

pub fn set_character_met(conn: &Connection, id: &str, is_met: bool) -> Result<()> {
    conn.execute(
        "UPDATE game_characters SET is_met = ?1, met_override = ?1 WHERE id = ?2",
        params![if is_met { 1 } else { 0 }, id],
    )?;
    Ok(())
}

pub fn delete_game_character(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_characters WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn clear_game_characters(conn: &Connection, game_id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_characters WHERE game_id = ?1", params![game_id])?;
    conn.execute("UPDATE games SET cast_scan_key = NULL WHERE id = ?1", params![game_id])?;
    Ok(())
}

pub fn pin_character_save(conn: &Connection, id: &str, save_slot_id: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE game_characters SET pinned_save_id = ?1 WHERE id = ?2",
        params![save_slot_id, id],
    )?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameArtItem {
    pub id: String,
    pub game_id: String,
    pub file_path: String,
    pub path: String,
    pub file_name: String,
    pub name: String,
    pub folder: String,
    pub category: String,
    pub character_id: Option<String>,
    pub character_name: Option<String>,
    pub spoiler_level: i32,
    pub is_favorite: bool,
    pub is_unlocked: bool,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub file_size_bytes: Option<i64>,
    pub palette_json: Option<String>,
    pub user_notes: Option<String>,
    pub source: String,
    pub created_at: String,
}

pub fn list_game_art(conn: &Connection, game_id: &str) -> Result<Vec<GameArtItem>> {
    let mut stmt = conn.prepare(
        "SELECT a.id, a.game_id, a.file_path, a.file_name, a.folder, a.category,
                a.character_id, c.name, a.spoiler_level, a.is_favorite, a.is_unlocked,
                a.width, a.height, a.file_size_bytes, a.palette_json, a.user_notes,
                a.source, a.created_at
         FROM game_art a
         LEFT JOIN game_characters c ON a.character_id = c.id
         WHERE a.game_id = ?1
         ORDER BY a.is_favorite DESC, a.folder ASC, a.file_name ASC",
    )?;

    let rows = stmt.query_map(params![game_id], |row| {
        let file_path: String = row.get(2)?;
        let file_name: String = row.get(3)?;
        let is_fav_int: i32 = row.get(9)?;
        let is_unlocked_int: i32 = row.get(10)?;
        Ok(GameArtItem {
            id: row.get(0)?,
            game_id: row.get(1)?,
            file_path: file_path.clone(),
            path: file_path,
            file_name: file_name.clone(),
            name: file_name,
            folder: row.get(4)?,
            category: row.get(5)?,
            character_id: row.get(6)?,
            character_name: row.get(7)?,
            spoiler_level: row.get(8)?,
            is_favorite: is_fav_int != 0,
            is_unlocked: is_unlocked_int != 0,
            width: row.get(11)?,
            height: row.get(12)?,
            file_size_bytes: row.get(13)?,
            palette_json: row.get(14)?,
            user_notes: row.get(15)?,
            source: row.get(16)?,
            created_at: row.get(17)?,
        })
    })?;

    let mut items = Vec::new();
    for r in rows {
        items.push(r?);
    }
    Ok(items)
}

pub fn save_game_art(conn: &Connection, game_id: &str, items: &[GameArtItem]) -> Result<()> {
    // Preserve existing user customizations: is_favorite, user_notes, character_id, spoiler_level
    let mut existing_custom: std::collections::HashMap<String, (bool, Option<String>, Option<String>, i32)> =
        std::collections::HashMap::new();
    if let Ok(existing) = list_game_art(conn, game_id) {
        let custom: Vec<_> = existing
            .into_iter()
            .map(|a| (format!("{}/{}", a.folder, a.file_name), a.id, (a.is_favorite, a.user_notes, a.character_id, a.spoiler_level)))
            .collect();
        // Two files can differ only in capitals, so a name as it is written replaces any in lowercase.
        existing_custom.extend(custom.iter().map(|(name, _, custom)| (name.to_lowercase(), custom.clone())));
        existing_custom.extend(custom.into_iter().flat_map(|(name, id, custom)| [(name, custom.clone()), (id, custom)]));
    }

    // Collapse extract duplicates (same on-disk file listed twice) before replace.
    let mut unique: Vec<&GameArtItem> = Vec::with_capacity(items.len());
    let mut listed = ListedFiles::default();
    for item in items {
        if listed.add(&item.file_path, &item.id).is_none() {
            unique.push(item);
        }
    }

    // Replace the catalog for this game so re-extracts / reindexes do not duplicate rows.
    purge_game_art_by_game(conn, game_id)?;

    for item in unique {
        let key = format!("{}/{}", item.folder, item.file_name);
        let (fav, notes, char_id, spoiler) = existing_custom
            .get(&item.id)
            .or_else(|| existing_custom.get(&key))
            .or_else(|| existing_custom.get(&key.to_lowercase()))
            .cloned()
            .unwrap_or((item.is_favorite, item.user_notes.clone(), item.character_id.clone(), item.spoiler_level));

        conn.execute(
            "INSERT INTO game_art (id, game_id, file_path, file_name, folder, category,
                                   character_id, spoiler_level, is_favorite, is_unlocked,
                                   width, height, file_size_bytes, palette_json, user_notes,
                                   source, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
             ON CONFLICT(id) DO UPDATE SET
                file_path = excluded.file_path,
                file_name = excluded.file_name,
                folder = excluded.folder,
                category = excluded.category,
                width = COALESCE(excluded.width, game_art.width),
                height = COALESCE(excluded.height, game_art.height),
                file_size_bytes = COALESCE(excluded.file_size_bytes, game_art.file_size_bytes),
                palette_json = COALESCE(excluded.palette_json, game_art.palette_json)",
            params![
                item.id,
                game_id,
                item.file_path,
                item.file_name,
                item.folder,
                item.category,
                char_id,
                spoiler,
                if fav { 1 } else { 0 },
                if item.is_unlocked { 1 } else { 0 },
                item.width,
                item.height,
                item.file_size_bytes,
                item.palette_json,
                notes,
                item.source,
                item.created_at,
            ],
        )?;
    }
    Ok(())
}

/// The art files listed so far, to notice one that is listed twice.
#[derive(Default)]
struct ListedFiles(std::collections::HashMap<String, Vec<(String, String)>>);

impl ListedFiles {
    /// The ID that this file is listed under already, if it is. Paths that differ only in capitals
    /// or slashes are one file on some drives and two on others, so then the drive is asked.
    fn add(&mut self, path: &str, id: &str) -> Option<String> {
        let real = |path: &str| crate::game_files::chosen::real(Path::new(path)).ok();
        let similar = self.0.entry(path.replace('\\', "/").to_lowercase()).or_default();
        let same = |other: &str| other == path || real(other).is_some_and(|other| real(path) == Some(other));
        if let Some((_, first)) = similar.iter().find(|(other, _)| same(other)) {
            return Some(first.clone());
        }
        similar.push((path.to_owned(), id.to_owned()));
        None
    }
}

/// Drop catalog duplicates (same game and file). Keeps the richer row (favorites, notes and cast
/// link preferred) and gives it what the reader added to the others. Older extracts sometimes
/// wrote twice.
pub fn dedupe_game_art(conn: &Connection, game_id: Option<&str>) -> Result<u32> {
    let rows: Vec<(String, String, String)> = conn
        .prepare(
            "SELECT id, game_id, file_path FROM game_art
             WHERE (?1 IS NULL OR game_id = ?1)
             ORDER BY game_id, is_favorite DESC,
                      (user_notes IS NOT NULL) DESC,
                      (character_id IS NOT NULL) DESC,
                      created_at DESC",
        )?
        .query_map(params![game_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<Result<_>>()?;

    let mut listed: std::collections::HashMap<String, ListedFiles> = Default::default();
    let mut removed = 0u32;
    let tx = conn.unchecked_transaction()?;
    for (id, game, path) in rows {
        let Some(kept) = listed.entry(game).or_default().add(&path, &id) else { continue };
        let notes = |id: &str| tx.query_row("SELECT user_notes FROM game_art WHERE id = ?1", [id], |row| row.get::<_, Option<String>>(0));
        let mut all = notes(&kept)?;
        add_note(&mut all, notes(&id)?.as_deref());
        tx.execute(
            "UPDATE game_art SET user_notes = ?2,
                character_id = coalesce(character_id, (SELECT character_id FROM game_art WHERE id = ?3))
             WHERE id = ?1",
            params![kept, all, id],
        )?;
        tx.execute("DELETE FROM game_art WHERE id = ?1", params![id])?;
        removed += 1;
    }
    tx.commit()?;
    Ok(removed)
}

pub fn toggle_art_favorite(conn: &Connection, id: &str, is_favorite: bool) -> Result<()> {
    conn.execute(
        "UPDATE game_art SET is_favorite = ?1 WHERE id = ?2",
        params![if is_favorite { 1 } else { 0 }, id],
    )?;
    Ok(())
}

pub fn update_art_user_notes(conn: &Connection, id: &str, user_notes: Option<&str>) -> Result<()> {
    conn.execute(
        "UPDATE game_art SET user_notes = ?1 WHERE id = ?2",
        params![user_notes, id],
    )?;
    Ok(())
}

pub fn delete_game_art(conn: &Connection, id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_art WHERE id = ?1", params![id])?;
    Ok(())
}

pub fn purge_game_art_by_game(conn: &Connection, game_id: &str) -> Result<()> {
    conn.execute("DELETE FROM game_art WHERE game_id = ?1", params![game_id])?;
    Ok(())
}

/// Re-run path heuristics on stored rows so Art Shelf categories stay current
/// when classifiers improve (no re-extract required).
///
/// Updates `category` always. Updates `spoiler_level` only when the user has not
/// left notes (notes are treated as a signal the row was hand-touched).
/// Clears cast links on bg/ui plates so empty room layers stop appearing under
/// cast-member filters.
fn art_classify_setting_key(game_id: &str) -> String {
    format!("art_classify_v:{game_id}")
}

/// Reclassify + re-link only when heuristics changed for this game (or never ran).
/// Opening Art Shelf used to redo this on every list and froze large libraries.
pub fn reclassify_game_art_if_stale(conn: &Connection, game_id: &str) -> Result<u32> {
    // Cheap: collapse any exact path duplicates left by older double-extracts.
    let _ = dedupe_game_art(conn, Some(game_id));

    let key = art_classify_setting_key(game_id);
    let current = crate::art::ART_CLASSIFY_VERSION.to_string();
    if get_setting(conn, &key)?.as_deref() == Some(current.as_str()) {
        return Ok(0);
    }
    let updated = reclassify_game_art(conn, game_id)?;
    set_setting(conn, &key, &current)?;
    Ok(updated)
}

/// Mark art classify version current after a fresh extract (already classified).
pub fn mark_art_classify_current(conn: &Connection, game_id: &str) -> Result<()> {
    set_setting(
        conn,
        &art_classify_setting_key(game_id),
        &crate::art::ART_CLASSIFY_VERSION.to_string(),
    )
}

pub fn reclassify_game_art(conn: &Connection, game_id: &str) -> Result<u32> {
    let items = list_game_art(conn, game_id)?;
    let cast: Vec<crate::art::PreparedCastMember> = list_game_characters(conn, game_id)?
        .into_iter()
        .map(|c| {
            crate::art::PreparedCastMember::from_member(&crate::art::ArtCastMember {
                id: c.id,
                name: c.name,
                aliases: c.aliases,
                notes: c.notes,
            })
        })
        .collect();

    let tx = conn.unchecked_transaction()?;
    let mut updated = 0u32;
    {
        let mut stmt = tx.prepare(
            "UPDATE game_art SET category = ?1, spoiler_level = ?2, character_id = ?3 WHERE id = ?4",
        )?;
        for item in items {
            let rel = if item.folder.is_empty() {
                item.file_name.clone()
            } else {
                format!("{}/{}", item.folder, item.file_name)
            };
            let category = crate::art::classify_category(&rel);
            let spoiler = crate::art::classify_spoiler_level(&rel, &category);
            let next_spoiler = if item.user_notes.is_some() {
                item.spoiler_level
            } else {
                spoiler
            };
            let drop_cast = matches!(category.as_str(), "bg" | "ui" | "other");
            // Re-link cast art when heuristics improve. Keep an existing character_id
            // when the matcher is unsure — except under a clear cast folder code, where
            // a stale link is more often cross-cast pollution than a manual assignment.
            let next_char = if drop_cast {
                None
            } else if let Some((id, _)) =
                crate::art::match_art_character_prepared(&rel, &category, &cast)
            {
                Some(id)
            } else if crate::art::cast_folder_code_for_reclassify(&rel).is_some() {
                None
            } else {
                item.character_id.clone()
            };
            let char_changed = next_char != item.character_id;
            if category != item.category || next_spoiler != item.spoiler_level || char_changed {
                stmt.execute(params![category, next_spoiler, next_char, item.id])?;
                updated += 1;
            }
        }
    }
    tx.commit()?;
    Ok(updated)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS games (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                path TEXT NOT NULL,
                engine TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS reading_sessions (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT NOT NULL,
                duration_secs INTEGER NOT NULL,
                notes TEXT,
                FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS game_routes (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                character_id TEXT,
                route_name TEXT NOT NULL,
                ending_type TEXT NOT NULL DEFAULT 'good',
                status TEXT NOT NULL DEFAULT 'unlocked',
                sort_order INTEGER NOT NULL DEFAULT 0,
                notes TEXT,
                save_file_path TEXT,
                save_slot_id TEXT,
                save_name TEXT,
                save_checkpoint_type TEXT,
                is_spoiler INTEGER NOT NULL DEFAULT 0,
                script_key TEXT,
                FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS game_route_choices (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                route_id TEXT,
                character_id TEXT,
                choice_text TEXT NOT NULL,
                choice_type TEXT NOT NULL DEFAULT 'good',
                consequence_notes TEXT,
                save_slot_id TEXT,
                sort_order INTEGER NOT NULL DEFAULT 0,
                FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS game_characters (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                vndb_id TEXT,
                name TEXT NOT NULL,
                original_name TEXT,
                role TEXT NOT NULL DEFAULT 'main',
                voice_actor TEXT,
                description TEXT,
                image_url TEXT,
                blood_type TEXT,
                height INTEGER,
                spoiler_level INTEGER NOT NULL DEFAULT 0,
                notes TEXT,
                sort_order INTEGER NOT NULL DEFAULT 0,
                aliases TEXT,
                revealed_name TEXT,
                is_met INTEGER NOT NULL DEFAULT 0,
                user_notes TEXT,
                source_aliases TEXT,
                met_override INTEGER,
                legacy_met INTEGER,
                dialogue_verified INTEGER NOT NULL DEFAULT 0,
                pinned_save_id TEXT,
                FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS game_art (
                id TEXT PRIMARY KEY,
                game_id TEXT NOT NULL,
                file_path TEXT NOT NULL,
                file_name TEXT NOT NULL,
                folder TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'other',
                character_id TEXT,
                spoiler_level INTEGER NOT NULL DEFAULT 0,
                is_favorite INTEGER NOT NULL DEFAULT 0,
                is_unlocked INTEGER NOT NULL DEFAULT 1,
                width INTEGER,
                height INTEGER,
                file_size_bytes INTEGER,
                palette_json TEXT,
                user_notes TEXT,
                source TEXT NOT NULL DEFAULT 'local',
                created_at TEXT NOT NULL,
                FOREIGN KEY (game_id) REFERENCES games(id) ON DELETE CASCADE,
                FOREIGN KEY (character_id) REFERENCES game_characters(id) ON DELETE SET NULL
            );
            ",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO games (id, title, path, engine) VALUES ('g1', 'Test Game', '/fake/path', 'renpy')",
            [],
        )
        .unwrap();
        conn
    }

    #[test]
    fn test_reading_sessions_lifecycle() {
        let conn = test_db();
        let session = ReadingSession {
            id: "s1".into(),
            game_id: "g1".into(),
            started_at: "2026-10-28T20:00:00Z".into(),
            ended_at: "2026-10-28T20:30:00Z".into(),
            duration_secs: 1800,
            notes: Some("Read chapter 1".into()),
        };

        log_reading_session(&conn, &session).expect("log session");

        let list = list_reading_sessions(&conn, Some("g1"), 10).expect("list sessions");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "s1");
        assert_eq!(list[0].duration_secs, 1800);
        assert_eq!(list[0].notes.as_deref(), Some("Read chapter 1"));

        update_reading_session_notes(&conn, "s1", Some("Updated notes")).expect("update notes");
        let list_updated = list_reading_sessions(&conn, Some("g1"), 10).expect("list sessions");
        assert_eq!(list_updated[0].notes.as_deref(), Some("Updated notes"));

        // A running session's checkpoints extend the same row; a deleted row reports 0.
        assert_eq!(extend_reading_session(&conn, "s1", "2026-01-01T02:00:00Z", 7200).unwrap(), 1);
        let extended = get_reading_session(&conn, "s1").unwrap().unwrap();
        assert_eq!(extended.duration_secs, 7200);
        assert_eq!(extended.ended_at, "2026-01-01T02:00:00Z");
        assert_eq!(extend_reading_session(&conn, "missing", "2026-01-01T02:00:00Z", 1).unwrap(), 0);

        delete_reading_session(&conn, "s1").expect("delete session");
        let empty_list = list_reading_sessions(&conn, Some("g1"), 10).expect("list sessions");
        assert_eq!(empty_list.len(), 0);
    }

    #[test]
    fn rescans_replace_scanner_aliases_but_keep_the_readers_own() {
        let conn = test_db();
        let ch = |id: &str, name: &str, aliases: Option<&str>| GameCharacter {
            id: id.into(),
            game_id: "g1".into(),
            vndb_id: None,
            name: name.into(),
            original_name: None,
            role: "main".into(),
            voice_actor: None,
            description: None,
            image_url: None,
            blood_type: None,
            height: None,
            spoiler_level: 0,
            notes: None,
            sort_order: 0,
            aliases: aliases.map(Into::into),
            revealed_name: None,
            is_met: false,
            user_notes: None,
            pinned_save_id: None,
        };
        let aliases_of = |id: &str| {
            list_game_characters(&conn, "g1").unwrap().into_iter().find(|c| c.id == id).and_then(|c| c.aliases)
        };

        // A scan proposes a wrong alias; the reader then adds one of their own.
        save_game_characters(&conn, "g1", &[ch("g1-local-pellam", "Pellam", Some("Zorble, Wrong"))]).unwrap();
        upsert_game_character(&conn, &ch("g1-local-pellam", "Pellam", Some("Zorble, Wrong, Pel"))).unwrap();

        // A better scan drops "Wrong" but keeps the reader's "Pel".
        save_game_characters(&conn, "g1", &[ch("g1-local-pellam", "Pellam", Some("Zorble"))]).unwrap();
        assert_eq!(aliases_of("g1-local-pellam").as_deref(), Some("Zorble, Pel"));
        // A scan with no aliases leaves only the reader's.
        save_game_characters(&conn, "g1", &[ch("g1-local-pellam", "Pellam", None)]).unwrap();
        assert_eq!(aliases_of("g1-local-pellam").as_deref(), Some("Pel"));
        // ...and keeps doing so on every later scan.
        save_game_characters(&conn, "g1", &[ch("g1-local-pellam", "Pellam", None)]).unwrap();
        assert_eq!(aliases_of("g1-local-pellam").as_deref(), Some("Pel"));

        // Rows from before sources were recorded: a local scan's aliases were the scan's,
        // a hand-made character's are the reader's.
        conn.execute(
            "INSERT INTO game_characters (id, game_id, name, role, sort_order, aliases, is_met) VALUES
             ('g1-local-mc', 'g1', 'Protagonist', 'protagonist', 0, 'Vessik', 1),
             ('manual-1', 'g1', 'Aria', 'main', 0, 'Ari', 0)",
            [],
        )
        .unwrap();
        save_game_characters(
            &conn,
            "g1",
            &[ch("g1-local-pellam", "Pellam", None), ch("g1-local-mc", "Protagonist", None), ch("manual-1", "Aria", None)],
        )
        .unwrap();
        assert_eq!(aliases_of("g1-local-mc"), None);
        assert_eq!(aliases_of("manual-1").as_deref(), Some("Ari"));
    }

    #[test]
    fn update_source_skips_bookmarks_and_prefers_primary() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();
        conn.execute(
            "INSERT INTO games (id, title, path, engine) VALUES ('g1', 'Test', '/game', 'renpy')",
            [],
        ).unwrap();
        let mut link = GameLink {
            id: "bookmark".into(), game_id: "g1".into(), provider: "custom".into(),
            url: "https://example.org".into(), label: None, role: "release".into(),
            check_mode: "none".into(), extra_json: None, is_primary_update: false,
        };
        add_game_link(&conn, &link).unwrap();
        assert!(primary_check_link(&conn, "g1").unwrap().is_none());
        link.id = "enabled".into();
        link.url.push_str("/game");
        link.check_mode = "html_scrape".into();
        add_game_link(&conn, &link).unwrap();
        assert_eq!(primary_check_link(&conn, "g1").unwrap().unwrap().id, "enabled");
        link.id = "preferred".into();
        link.url.push_str("/latest");
        link.is_primary_update = true;
        add_game_link(&conn, &link).unwrap();
        assert_eq!(primary_check_link(&conn, "g1").unwrap().unwrap().id, "preferred");
    }

    #[test]
    fn consolidated_cast_keeps_notes_progress_and_route_links() {
        let conn = test_db();
        let make = |id: &str, name: &str| GameCharacter {
            id: id.into(), game_id: "g1".into(), name: name.into(), role: "main".into(),
            vndb_id: None, original_name: None, voice_actor: None, description: None,
            image_url: None, blood_type: None, height: None, spoiler_level: 0, notes: None,
            sort_order: 0, aliases: None, revealed_name: None, is_met: false, user_notes: None,
            pinned_save_id: None,
        };
        let mut story = make("story", "Aria");
        story.user_notes = Some("Story note".into());
        let mut chat = make("chat", "AriaChatName");
        chat.user_notes = Some("Chat note".into());
        chat.is_met = true;
        save_game_characters(&conn, "g1", &[story, chat]).unwrap();
        conn.execute("INSERT INTO game_routes (id, game_id, character_id, route_name) VALUES ('r','g1','chat','Route')", []).unwrap();
        let redirects = [("chat".into(), "story".into())].into_iter().collect();
        save_cast_with_redirects(&conn, "g1", &[make("story", "Aria")], &redirects, false).unwrap();
        let cast = list_game_characters(&conn, "g1").unwrap();
        assert_eq!(cast.len(), 1);
        assert!(cast[0].is_met);
        assert_eq!(cast[0].user_notes.as_deref(), Some("Story note\n\nChat note"));
        let linked: String = conn.query_row("SELECT character_id FROM game_routes WHERE id='r'", [], |row| row.get(0)).unwrap();
        assert_eq!(linked, "story");
    }

    fn cast_member(id: &str, vndb_id: Option<&str>, name: &str) -> GameCharacter {
        GameCharacter {
            id: id.into(), game_id: "g1".into(), name: name.into(), role: "side".into(),
            vndb_id: vndb_id.map(Into::into), original_name: None, voice_actor: None, description: None,
            image_url: None, blood_type: None, height: None, spoiler_level: 0, notes: None,
            sort_order: 0, aliases: None, revealed_name: None, is_met: false, user_notes: None,
            pinned_save_id: None,
        }
    }

    /// A new scan, or VNDB, may no longer list someone the reader has written about.
    #[test]
    fn a_new_cast_list_keeps_characters_with_reader_data() {
        let conn = test_db();
        let names = ["Noted", "Pinned", "Marked", "Nicknamed", "Routed", "Chosen", "Plain"];
        let cast: Vec<_> = names.iter().map(|name| cast_member(&format!("g1-local-{name}"), None, name)).collect();
        let listed = cast_member("g1-c7", Some("c7"), "Listed");
        save_game_characters(&conn, "g1", &[cast.clone(), vec![listed]].concat()).unwrap();
        update_character_user_notes(&conn, "g1-local-Noted", Some("Ask about the key")).unwrap();
        update_character_user_notes(&conn, "g1-c7", Some("From the prologue")).unwrap();
        pin_character_save(&conn, "g1-local-Pinned", Some("1-1")).unwrap();
        set_character_met(&conn, "g1-local-Marked", true).unwrap();
        upsert_game_character(&conn, &GameCharacter { aliases: Some("Nick".into()), ..cast[3].clone() }).unwrap();
        conn.execute("INSERT INTO game_routes (id, game_id, character_id, route_name) VALUES ('r', 'g1', 'g1-local-Routed', 'Route')", []).unwrap();
        conn.execute("INSERT INTO game_route_choices (id, game_id, character_id, choice_text) VALUES ('c', 'g1', 'g1-local-Chosen', 'Stay')", []).unwrap();

        // Twice: what was kept once is kept again.
        for _ in 0..2 {
            save_game_characters(&conn, "g1", &[cast_member("g1-local-new", None, "New")]).unwrap();
            let left = list_game_characters(&conn, "g1").unwrap();
            let mut left_names: Vec<_> = left.iter().map(|c| c.name.as_str()).collect();
            left_names.sort();
            assert_eq!(left_names, ["Chosen", "Listed", "Marked", "New", "Nicknamed", "Noted", "Pinned", "Routed"]);
            let by_name = |name: &str| left.iter().find(|c| c.name == name).unwrap();
            assert_eq!(by_name("Noted").user_notes.as_deref(), Some("Ask about the key"));
            assert_eq!(by_name("Listed").user_notes.as_deref(), Some("From the prologue"));
            assert_eq!(by_name("Pinned").pinned_save_id.as_deref(), Some("1-1"));
            assert!(by_name("Marked").is_met);
        }
    }

    /// VNDB's entry takes the place of one that a scan found.
    #[test]
    fn a_character_under_a_new_entry_keeps_the_readers_data() {
        let conn = test_db();
        save_game_characters(&conn, "g1", &[cast_member("g1-local-mara", None, "Mara"), cast_member("g1-c1", Some("c1"), "Mara Quill")]).unwrap();
        update_character_user_notes(&conn, "g1-local-mara", Some("Likes tea")).unwrap();
        update_character_user_notes(&conn, "g1-c1", Some("Lighthouse keeper")).unwrap();
        pin_character_save(&conn, "g1-local-mara", Some("2-1")).unwrap();
        set_character_met(&conn, "g1-local-mara", true).unwrap();
        conn.execute("INSERT INTO game_routes (id, game_id, character_id, route_name) VALUES ('r', 'g1', 'g1-local-mara', 'Route')", []).unwrap();

        // As `refresh_game_characters` does.
        let found = list_game_characters(&conn, "g1").unwrap().into_iter().filter(|c| c.vndb_id.is_none()).collect();
        let merged = crate::cast::merge_cast(vec![cast_member("g1-c1", Some("c1"), "Mara Quill")], found);
        save_game_characters(&conn, "g1", &merged).unwrap();
        save_game_characters(&conn, "g1", &list_game_characters(&conn, "g1").unwrap()).unwrap();

        let cast = list_game_characters(&conn, "g1").unwrap();
        assert_eq!(cast.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["g1-c1"]);
        let mut notes: Vec<_> = cast[0].user_notes.as_deref().unwrap().split("\n\n").collect();
        notes.sort();
        assert_eq!(notes, ["Lighthouse keeper", "Likes tea"]);
        assert_eq!(cast[0].pinned_save_id.as_deref(), Some("2-1"));
        assert!(cast[0].is_met);
        let linked: Option<String> = conn.query_row("SELECT character_id FROM game_routes WHERE id = 'r'", [], |row| row.get(0)).unwrap();
        assert_eq!(linked.as_deref(), Some("g1-c1"));
        // The reader's mark still wins over a later scan.
        let overridden: Option<i64> = conn.query_row("SELECT met_override FROM game_characters WHERE id = 'g1-c1'", [], |row| row.get(0)).unwrap();
        assert_eq!(overridden, Some(1));
    }

    #[test]
    fn verified_scan_repairs_legacy_encounters_and_keeps_notes_and_overrides() {
        let conn = test_db();
        conn.execute("INSERT INTO game_characters(id,game_id,name,role,sort_order,is_met,user_notes)
            VALUES ('g1-local-x','g1','Aria','main',0,1,'note'), ('other','g1','Other','side',1,1,NULL)", []).unwrap();
        let mut cast = list_game_characters(&conn, "g1").unwrap();
        for c in &mut cast {
            c.is_met = false;
            c.user_notes = None;
        }
        save_game_characters(&conn, "g1", &cast).unwrap();
        assert!(list_game_characters(&conn, "g1").unwrap().iter().all(|c| c.is_met));
        save_cast_with_redirects(&conn, "g1", &cast, &Default::default(), true).unwrap();
        let result = list_game_characters(&conn, "g1").unwrap();
        assert!(!result[0].is_met);
        assert_eq!(result[0].user_notes.as_deref(), Some("note"));
        assert!(result[1].is_met);
        set_character_met(&conn, "g1-local-x", true).unwrap();
        save_cast_with_redirects(&conn, "g1", &cast, &Default::default(), true).unwrap();
        assert!(list_game_characters(&conn, "g1").unwrap()[0].is_met);
        set_character_met(&conn, "g1-local-x", false).unwrap();
        cast[0].is_met = true;
        save_cast_with_redirects(&conn, "g1", &cast, &Default::default(), true).unwrap();
        assert!(!list_game_characters(&conn, "g1").unwrap()[0].is_met);
    }

    #[test]
    fn test_game_characters_lifecycle() {
        let conn = test_db();
        let characters = vec![
            GameCharacter {
                id: "c1".into(),
                game_id: "g1".into(),
                vndb_id: Some("c9000023".into()),
                name: "Perrin Oatley".into(),
                original_name: Some("ペリン".into()),
                role: "main".into(),
                voice_actor: Some("Sample Voice".into()),
                description: Some("Bakes bread for the village.".into()),
                image_url: Some("https://example.com/portrait.jpg".into()),
                blood_type: None,
                height: None,
                spoiler_level: 0,
                notes: None,
                sort_order: 1,
                aliases: Some("The Baker".into()),
                revealed_name: None,
                is_met: false,
                user_notes: Some("Met at the market".into()),
                pinned_save_id: None,
            },
            GameCharacter {
                id: "c2".into(),
                game_id: "g1".into(),
                vndb_id: Some("c9000032".into()),
                name: "Tilda Marsh".into(),
                original_name: Some("ティルダ".into()),
                role: "primary".into(),
                voice_actor: None,
                description: Some("Looks after the orchard.".into()),
                image_url: None,
                blood_type: None,
                height: Some(171),
                spoiler_level: 1,
                notes: None,
                sort_order: 2,
                aliases: None,
                revealed_name: None,
                is_met: true,
                user_notes: None,
                pinned_save_id: None,
            },
        ];

        save_game_characters(&conn, "g1", &characters).expect("save characters");
        let list = list_game_characters(&conn, "g1").expect("list characters");
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "Perrin Oatley");
        assert_eq!(list[0].user_notes.as_deref(), Some("Met at the market"));
        assert!(!list[0].is_met);
        assert!(list[1].is_met);

        set_character_met(&conn, "c1", true).expect("set met");
        update_character_user_notes(&conn, "c1", Some("Updated player notes")).expect("update notes");
        let updated = list_game_characters(&conn, "g1").expect("list characters");
        assert!(updated[0].is_met);
        assert_eq!(updated[0].user_notes.as_deref(), Some("Updated player notes"));

        delete_game_character(&conn, "c1").expect("delete single character");
        let remaining = list_game_characters(&conn, "g1").expect("list characters");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "c2");
    }

    #[test]
    fn test_game_routes_crud() {
        let conn = test_db();
        let route = GameRoute {
            id: "r1".into(),
            game_id: "g1".into(),
            character_id: Some("c1".into()),
            route_name: "Heroine Route".into(),
            ending_type: "good".into(),
            status: "unlocked".into(),
            sort_order: 1,
            notes: None,
            save_file_path: Some("/saves/1-1.save".into()),
            save_slot_id: Some("1-1".into()),
            save_name: Some("Slot 1".into()),
            save_checkpoint_type: Some("start".into()),
            is_spoiler: true,
            script_key: Some("sel:route:Route.Doc".into()),
        };

        upsert_game_route(&conn, &route).expect("upsert route");

        let list = list_game_routes(&conn, "g1").expect("list routes");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].route_name, "Heroine Route");
        assert_eq!(list[0].character_id.as_deref(), Some("c1"));
        assert_eq!(list[0].status, "unlocked");
        assert_eq!(list[0].save_slot_id.as_deref(), Some("1-1"));
        assert_eq!(list[0].save_checkpoint_type.as_deref(), Some("start"));
        assert!(list[0].is_spoiler);
        assert_eq!(list[0].script_key.as_deref(), Some("sel:route:Route.Doc"));

        // Update status to completed and change to ending checkpoint
        let mut updated = route.clone();
        updated.status = "completed".into();
        updated.save_checkpoint_type = Some("end".into());
        updated.is_spoiler = false;
        upsert_game_route(&conn, &updated).expect("update route");

        let list2 = list_game_routes(&conn, "g1").expect("list routes again");
        assert_eq!(list2.len(), 1);
        assert_eq!(list2[0].status, "completed");
        assert_eq!(list2[0].save_checkpoint_type.as_deref(), Some("end"));
        assert!(!list2[0].is_spoiler);

        // Delete route
        delete_game_route(&conn, "r1").expect("delete route");
        let list3 = list_game_routes(&conn, "g1").expect("list routes after delete");
        assert_eq!(list3.len(), 0);
    }

    #[test]
    fn clear_routes_is_scoped_to_one_game_and_can_be_undone() {
        let conn = test_db();
        let route = |id: &str, game: &str| GameRoute {
            id: id.into(),
            game_id: game.into(),
            character_id: None,
            route_name: format!("Route {id}"),
            ending_type: "other".into(),
            status: "completed".into(),
            sort_order: 0,
            notes: Some("my notes".into()),
            save_file_path: None,
            save_slot_id: None,
            save_name: None,
            save_checkpoint_type: None,
            is_spoiler: false,
            script_key: None,
        };
        let choice = |id: &str, game: &str, route_id: &str| GameRouteChoice {
            id: id.into(),
            game_id: game.into(),
            route_id: Some(route_id.into()),
            character_id: None,
            choice_text: "Go left".into(),
            choice_type: "good".into(),
            consequence_notes: None,
            save_slot_id: None,
            sort_order: 0,
        };
        let mine = RouteSnapshot {
            routes: vec![route("r1", "g1"), route("r2", "g1")],
            choices: vec![choice("c1", "g1", "r1")],
        };
        conn.execute("INSERT OR IGNORE INTO games (id, title, path, engine) VALUES ('g2', 'Other', '/x', 'renpy')", [])
            .unwrap();
        save_game_routes_batch(&conn, "g1", &mine).expect("batch save");
        save_game_routes_batch(
            &conn,
            "g2",
            &RouteSnapshot { routes: vec![route("other", "g2")], choices: vec![choice("oc", "g2", "other")] },
        )
        .expect("other game");

        let removed = clear_game_routes(&conn, "g1").expect("clear");
        assert_eq!(removed.routes.len(), 2);
        assert_eq!(removed.choices.len(), 1);
        assert!(list_game_routes(&conn, "g1").unwrap().is_empty());
        assert!(list_game_route_choices(&conn, "g1").unwrap().is_empty());
        // Another game's routes are untouched.
        assert_eq!(list_game_routes(&conn, "g2").unwrap().len(), 1);
        assert_eq!(list_game_route_choices(&conn, "g2").unwrap().len(), 1);

        // Undo puts back exactly what was there, progress and notes included.
        save_game_routes_batch(&conn, "g1", &removed).expect("undo");
        let back = list_game_routes(&conn, "g1").unwrap();
        assert_eq!(back.len(), 2);
        assert!(back.iter().all(|r| r.status == "completed" && r.notes.as_deref() == Some("my notes")));
        assert_eq!(list_game_route_choices(&conn, "g1").unwrap().len(), 1);

        // A batch for one game can't write rows into another, and fails as a whole.
        let mixed = RouteSnapshot { routes: vec![route("r9", "g1"), route("x", "g2")], choices: vec![] };
        assert!(save_game_routes_batch(&conn, "g1", &mixed).is_err());
        assert!(list_game_routes(&conn, "g1").unwrap().iter().all(|r| r.id != "r9"));
    }

    #[test]
    fn a_stored_development_status_is_kept_and_a_missing_one_is_not_set() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();
        conn.execute_batch(
            "INSERT INTO games (id, title, path, engine, dev_status) VALUES
                ('kept', 'Kept', '/kept', 'other', 'in_development'),
                ('none', 'None', '/none', 'other', NULL);",
        )
        .unwrap();
        drop(conn);
        let conn = init_db(temp.path()).unwrap();
        assert_eq!(get_game(&conn, "kept").unwrap().unwrap().dev_status, "in_development");
        assert_eq!(get_game(&conn, "none").unwrap().unwrap().dev_status, "unknown");
    }

    #[test]
    fn route_spoiler_migration_flags_true_endings_and_repairs_masked_names() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE game_characters (id TEXT PRIMARY KEY, name TEXT NOT NULL);
             CREATE TABLE game_routes (
                id TEXT PRIMARY KEY, character_id TEXT, route_name TEXT NOT NULL,
                ending_type TEXT NOT NULL DEFAULT 'good'
             );
             INSERT INTO game_characters VALUES ('c1', 'Gorvan');
             INSERT INTO game_routes VALUES ('r1', 'c1', '??? - Good Ending', 'good');
             INSERT INTO game_routes VALUES ('r2', NULL, 'True Ending', 'true');
             INSERT INTO game_routes VALUES ('r3', NULL, 'Bad Ending 1', 'bad');
             INSERT INTO game_routes VALUES ('r4', 'gone', '??? - Bad Ending', 'bad');",
        )
        .unwrap();

        migrate_route_spoilers(&conn).unwrap();

        let row = |id: &str| -> (String, i64) {
            conn.query_row(
                "SELECT route_name, is_spoiler FROM game_routes WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        assert_eq!(row("r1"), ("Gorvan - Good Ending".to_string(), 1));
        assert_eq!(row("r2"), ("True Ending".to_string(), 1));
        // Bad endings are no longer hidden just for being bad.
        assert_eq!(row("r3"), ("Bad Ending 1".to_string(), 0));
        // No character to restore the name from: left alone.
        assert_eq!(row("r4"), ("??? - Bad Ending".to_string(), 0));

        // A second run must not re-flag a true ending the reader has since unmarked.
        conn.execute("UPDATE game_routes SET is_spoiler = 0 WHERE id = 'r2'", []).unwrap();
        migrate_route_spoilers(&conn).unwrap();
        assert_eq!(row("r2").1, 0);
    }

    #[test]
    fn route_spoiler_policy_round_trips() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE games (id TEXT PRIMARY KEY, route_spoiler_policy TEXT);
             INSERT INTO games (id) VALUES ('g1');",
        )
        .unwrap();
        let read = || -> Option<String> {
            conn.query_row("SELECT route_spoiler_policy FROM games WHERE id = 'g1'", [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!(read(), None);
        set_game_route_spoiler_policy(&conn, "g1", Some("unreached")).unwrap();
        assert_eq!(read().as_deref(), Some("unreached"));
        set_game_route_spoiler_policy(&conn, "g1", None).unwrap();
        assert_eq!(read(), None);
    }

    #[test]
    fn test_game_route_choices_crud() {
        let conn = test_db();
        let choice = GameRouteChoice {
            id: "ch1".into(),
            game_id: "g1".into(),
            route_id: Some("r1".into()),
            character_id: Some("c1".into()),
            choice_text: "Take her hand".into(),
            choice_type: "good".into(),
            consequence_notes: Some("+1 Affection".into()),
            save_slot_id: Some("1-2".into()),
            sort_order: 1,
        };

        upsert_game_route_choice(&conn, &choice).expect("upsert choice");

        let list = list_game_route_choices(&conn, "g1").expect("list choices");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].choice_text, "Take her hand");
        assert_eq!(list[0].choice_type, "good");
        assert_eq!(list[0].character_id.as_deref(), Some("c1"));
        assert_eq!(list[0].consequence_notes.as_deref(), Some("+1 Affection"));
        assert_eq!(list[0].save_slot_id.as_deref(), Some("1-2"));

        let mut updated = choice.clone();
        updated.choice_type = "bad".into();
        updated.consequence_notes = Some("Leads to bad end".into());
        upsert_game_route_choice(&conn, &updated).expect("update choice");

        let list2 = list_game_route_choices(&conn, "g1").expect("list choices again");
        assert_eq!(list2[0].choice_type, "bad");
        assert_eq!(list2[0].consequence_notes.as_deref(), Some("Leads to bad end"));

        delete_game_route_choice(&conn, "ch1").expect("delete choice");
        let list3 = list_game_route_choices(&conn, "g1").expect("list choices after delete");
        assert_eq!(list3.len(), 0);
    }

    #[test]
    fn length_override_and_script_estimate_round_trip() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();
        conn.execute(
            "INSERT INTO games (id, title, path, engine) VALUES ('len1', 'Paths Not Taken', '/games/pnt', 'renpy')",
            [],
        )
        .unwrap();

        let fresh = get_game(&conn, "len1").unwrap().unwrap();
        assert_eq!(fresh.length_override_minutes, None);
        assert_eq!(fresh.script_length_minutes, None);
        assert_eq!(fresh.script_word_count, None);

        set_game_length_override(&conn, "len1", Some(12 * 60)).unwrap();
        set_game_script_length(&conn, "len1", Some((500, 90_000))).unwrap();
        let set = get_game(&conn, "len1").unwrap().unwrap();
        assert_eq!(set.length_override_minutes, Some(720));
        assert_eq!(set.script_length_minutes, Some(500));
        assert_eq!(set.script_word_count, Some(90_000));

        // A partial update from the UI (which rewrites the whole row) must not drop either.
        let update: UpdateGame =
            serde_json::from_value(serde_json::json!({ "id": "len1", "status": "reading" })).unwrap();
        let updated = apply_game_update(&conn, &update).unwrap().unwrap();
        assert_eq!(updated.status, "reading");
        assert_eq!(updated.length_override_minutes, Some(720));
        assert_eq!(updated.script_length_minutes, Some(500));

        // Clearing the override leaves the script estimate to fall back on.
        set_game_length_override(&conn, "len1", None).unwrap();
        let cleared = get_game(&conn, "len1").unwrap().unwrap();
        assert_eq!(cleared.length_override_minutes, None);
        assert_eq!(cleared.script_length_minutes, Some(500));

        // Progress offset: set, survive a row update, go negative, clear.
        assert_eq!(cleared.progress_offset_minutes, None);
        set_game_progress_offset(&conn, "len1", Some(240.0)).unwrap();
        let again = apply_game_update(&conn, &update).unwrap().unwrap();
        assert_eq!(again.progress_offset_minutes, Some(240.0));
        set_game_progress_offset(&conn, "len1", Some(-30.0)).unwrap();
        assert_eq!(get_game(&conn, "len1").unwrap().unwrap().progress_offset_minutes, Some(-30.0));
        set_game_progress_offset(&conn, "len1", Some(1.75)).unwrap();
        assert_eq!(get_game(&conn, "len1").unwrap().unwrap().progress_offset_minutes, Some(1.75));
        set_game_progress_offset(&conn, "len1", None).unwrap();
        assert_eq!(get_game(&conn, "len1").unwrap().unwrap().progress_offset_minutes, None);

        set_game_script_length(&conn, "len1", None).unwrap();
        let none = get_game(&conn, "len1").unwrap().unwrap();
        assert_eq!(none.script_length_minutes, None);
        assert_eq!(none.script_word_count, None);
    }

    #[test]
    fn length_columns_are_added_to_an_existing_library() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE games (id TEXT PRIMARY KEY, title TEXT NOT NULL, path TEXT NOT NULL, engine TEXT NOT NULL);",
        )
        .unwrap();
        for col in ["length_override_minutes", "script_length_minutes", "script_word_count", "progress_offset_minutes"] {
            ensure_column(&conn, "games", col, "INTEGER").unwrap();
            ensure_column(&conn, "games", col, "INTEGER").unwrap(); // idempotent
            assert!(column_exists(&conn, "games", col).unwrap());
        }
    }

    fn entry(id: &str, title: &str, path: &Path) -> Game {
        serde_json::from_value(serde_json::json!({
            "id": id, "title": title, "path": path, "engine": "renpy", "sandboxed": true, "status": "unread",
            "dev_status": "unknown", "date_added": "2026-01-01T00:00:00Z", "play_time_secs": 0, "tags": [],
        }))
        .unwrap()
    }

    fn column_names(conn: &Connection, table: &str) -> Vec<(String, String, bool)> {
        let mut columns = conn.prepare(&format!("PRAGMA table_info({table})")).unwrap();
        // A column that may stay empty, or that has a default, is left alone.
        let row = |r: &rusqlite::Row<'_>| Ok((r.get(1)?, r.get(2)?, r.get::<_, bool>(3)? && r.get::<_, Option<String>>(4)?.is_none() || r.get::<_, i64>(5)? > 0));
        columns.query_map([], row).unwrap().map(Result::unwrap).collect()
    }

    /// Every row of every table, as text.
    fn everything(conn: &Connection) -> Vec<String> {
        let mut tables = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name").unwrap();
        let tables: Vec<String> = tables.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        let mut rows = Vec::new();
        for table in tables {
            let mut all = conn.prepare(&format!("SELECT * FROM {table} ORDER BY 1, 2")).unwrap();
            let count = all.column_count();
            let row = |r: &rusqlite::Row<'_>| (0..count).map(|i| r.get::<_, rusqlite::types::Value>(i)).collect::<Result<Vec<_>>>();
            rows.extend(all.query_map([], row).unwrap().map(|row| format!("{table}: {:?}", row.unwrap())));
        }
        rows
    }

    /// Put one row about `game` in every table that can hold one, whatever it is for.
    fn read_a_while(conn: &Connection, game: &str) {
        conn.execute("UPDATE games SET play_time_secs = 480, status = 'reading', notes = 'Mine' WHERE id = ?1", [game]).unwrap();
        conn.pragma_update(None, "foreign_keys", false).unwrap();
        let mut tables = conn.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap();
        let tables: Vec<String> = tables.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        let mut filled = 0;
        for table in tables {
            let columns = column_names(conn, &table);
            if !columns.iter().any(|(name, ..)| name == "game_id") {
                continue;
            }
            let (names, values): (Vec<_>, Vec<_>) = columns
                .iter()
                .filter(|(name, _, needed)| *needed || name == "game_id")
                .map(|(name, kind, _)| {
                    let value = match (name.as_str(), kind.as_str()) {
                        ("game_id", _) => format!("'{game}'"),
                        (_, "TEXT") => format!("'{table}-{game}'"),
                        _ => "1".into(),
                    };
                    (name.as_str(), value)
                })
                .unzip();
            conn.execute(&format!("INSERT INTO {table} ({}) VALUES ({})", names.join(", "), values.join(", ")), []).expect(&table);
            filled += 1;
        }
        assert!(filled >= 10, "only {filled} tables");
        conn.pragma_update(None, "foreign_keys", true).unwrap();
    }

    /// Two titles can share a name: two versions, a demo and the full game, or two different games.
    #[test]
    fn starting_vncove_never_removes_or_changes_a_title() {
        let cover = Some("/covers/any.jpg".to_string());
        for (case, read_cover, new_cover, read_is_there, same_folder) in [
            ("a second version", None, None, true, false),
            ("a second version with a cover", None, cover.clone(), true, false),
            ("a second version, and the first has the cover", cover.clone(), None, true, false),
            ("both have a cover", cover.clone(), cover.clone(), true, false),
            ("the first is on a drive that isn't connected", None, cover.clone(), false, false),
            ("the same folder added twice", None, cover.clone(), true, true),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let (first, second) = (temp.path().join("Lantern-1.0"), temp.path().join("Lantern-1.1"));
            std::fs::create_dir_all(&second).unwrap();
            if read_is_there {
                std::fs::create_dir_all(&first).unwrap();
            }
            let conn = init_db(temp.path()).unwrap();
            let read = Game { cover_image: read_cover, ..entry("read", "Paper Lantern", &first) };
            crate::installs::add(&conn, &read).unwrap();
            read_a_while(&conn, "read");
            let folder = if same_folder { &first } else { &second };
            let new = Game { cover_image: new_cover, vndb_id: Some("v1".into()), ..entry("new", " paper lantern", folder) };
            crate::installs::add(&conn, &new).unwrap();
            let before = everything(&conn);
            drop(conn);
            for start in 1..=3 {
                let conn = init_db(temp.path()).unwrap();
                assert_eq!(everything(&conn), before, "{case}, start {start}");
            }
        }
    }

    #[test]
    fn saves_pulled_from_a_sync_folder_go_to_the_title_they_were_pulled_for() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();
        for id in ["other", "linked"] {
            add_game(&conn, &entry(id, "Paper Lantern", Path::new(&format!("/games/{id}")))).unwrap();
        }
        let pulled = Game { notes: Some("Pulled".into()), ..entry("pulled", "Paper Lantern", Path::new("/library/Paper Lantern")) };
        assert_eq!(save_pulled_game(&conn, Some("linked"), &pulled).unwrap().id, "linked");
        let path = |id: &str| get_game(&conn, id).unwrap().map(|game| game.path);
        assert_eq!(path("linked").as_deref(), Some("/library/Paper Lantern"));
        assert_eq!(path("other").as_deref(), Some("/games/other"));
        assert_eq!(path("pulled"), None);
        // Not for a title in the library, so an equal name means nothing.
        assert_eq!(save_pulled_game(&conn, None, &pulled).unwrap().id, "pulled");
        assert_eq!(path("other").as_deref(), Some("/games/other"));
    }

    #[test]
    fn test_keep_old_versions_persistence() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();
        let g = Game {
            id: "keep-test".into(),
            title: "Retention VN".into(),
            path: "/path/to/retention".into(),
            engine: "renpy".into(),
            cover_image: None,
            vndb_id: None,
            status: "unread".into(),
            dev_status: "completed".into(),
            rating: None,
            notes: None,
            date_added: "2026-01-01T00:00:00Z".into(),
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
            sandboxed: false,
            missing_build: false,
            managed_install: true,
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
            keep_old_versions: Some("always".into()),
            route_tracking_mode: None,
            length_override_minutes: None,
            script_length_minutes: None,
            script_word_count: None,
            progress_offset_minutes: None,
            route_spoiler_policy: None,
            tags: vec![],
        };

        add_game(&conn, &g).expect("add game");
        let fetched = get_game(&conn, "keep-test").unwrap().unwrap();
        assert_eq!(fetched.keep_old_versions.as_deref(), Some("always"));

        // Update via partial map
        let mut fields = serde_json::Map::new();
        fields.insert("keep_old_versions".into(), serde_json::Value::String("never".into()));
        let update = UpdateGame {
            id: "keep-test".into(),
            fields,
        };
        let updated = apply_game_update(&conn, &update).unwrap().unwrap();
        assert_eq!(updated.keep_old_versions.as_deref(), Some("never"));

        let refetched = get_game(&conn, "keep-test").unwrap().unwrap();
        assert_eq!(refetched.keep_old_versions.as_deref(), Some("never"));
    }

    #[test]
    fn repeated_checks_keep_one_pending_row_and_respect_dismissal() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();
        // Only the updates table matters here.
        conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        let rows = |status: &str| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM updates WHERE game_id = 'g' AND status = ?1", [status], |r| r.get(0)).unwrap()
        };
        for at in ["2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z"] {
            upsert_pending_update(&conn, "g", Some("1.2"), Some("Update"), Some("itch.io"), None, at).unwrap();
        }
        assert_eq!(rows("pending"), 1);
        dismiss_pending_updates(&conn, "g", "2026-01-03T00:00:00Z").unwrap();
        upsert_pending_update(&conn, "g", Some(" 1.2 "), Some("Update"), Some("itch.io"), None, "2026-01-04T00:00:00Z").unwrap();
        assert_eq!(rows("pending"), 0);
        upsert_pending_update(&conn, "g", Some("1.3"), Some("Update"), Some("itch.io"), None, "2026-01-05T00:00:00Z").unwrap();
        assert_eq!(rows("pending"), 1);
        resolve_installed_updates(&conn, "g", Some("1.2")).unwrap();
        assert_eq!(rows("pending"), 1);
        resolve_installed_updates(&conn, "g", Some("1.3")).unwrap();
        assert_eq!(rows("pending"), 0);
        assert_eq!(rows("applied"), 1);
    }

    #[test]
    fn test_reconcile_noisy_pending() {
        let temp = tempfile::tempdir().unwrap();
        let conn = init_db(temp.path()).unwrap();

        // Game 1: version is NULL, has noisy 5.744.266 update
        let g1 = Game {
            id: "g1".into(),
            title: "Game 1".into(),
            path: "/path/1".into(),
            engine: "renpy".into(),
            cover_image: None,
            vndb_id: None,
            status: "unread".into(),
            dev_status: "in_development".into(),
            rating: None,
            notes: None,
            date_added: "2026-01-01T00:00:00Z".into(),
            last_played: None,
            play_time_secs: 0,
            version: None,
            itch_url: Some("https://example.itch.io/g1".into()),
            patreon_url: None,
            vndb_rating: None,
            vndb_description: None,
            developer: None,
            publishers: None,
            vndb_length: None,
            vndb_relations: None,
            sandboxed: false,
            missing_build: false,
            managed_install: true,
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
        };
        add_game(&conn, &g1).unwrap();

        record_update_with_status(
            &conn,
            "g1",
            Some("5.744.266"),
            Some("Update available: 5.744.266"),
            Some("itch.io"),
            Some("https://example.itch.io/g1"),
            "2026-01-01T00:00:00Z",
            "pending",
        )
        .unwrap();

        // Game 2: version is 1.0, has pending update 1.0 (already installed)
        let mut g2 = g1.clone();
        g2.id = "g2".into();
        g2.version = Some("1.0".into());
        add_game(&conn, &g2).unwrap();

        record_update_with_status(
            &conn,
            "g2",
            Some("v1.0"),
            Some("Update available: v1.0"),
            Some("itch.io"),
            None,
            "2026-01-01T00:00:00Z",
            "pending",
        )
        .unwrap();

        let pending_before = list_pending_updates(&conn).unwrap();
        assert_eq!(pending_before.len(), 2);

        reconcile_noisy_pending(&conn).unwrap();

        let pending_after = list_pending_updates(&conn).unwrap();
        assert_eq!(pending_after.len(), 0);

        let g1_updates = list_updates_for_game(&conn, "g1").unwrap();
        assert_eq!(g1_updates[0].status, "dismissed");

        let g2_updates = list_updates_for_game(&conn, "g2").unwrap();
        assert_eq!(g2_updates[0].status, "applied");
    }

    #[test]
    fn test_game_art_lifecycle() {
        let conn = test_db();
        let items = vec![
            GameArtItem {
                id: "art_1".into(),
                game_id: "g1".into(),
                file_path: "/fake/path/images/cg/sunset.png".into(),
                path: "/fake/path/images/cg/sunset.png".into(),
                file_name: "sunset.png".into(),
                name: "sunset.png".into(),
                folder: "images/cg".into(),
                category: "cg".into(),
                character_id: None,
                character_name: None,
                spoiler_level: 1,
                is_favorite: false,
                is_unlocked: true,
                width: Some(1920),
                height: Some(1080),
                file_size_bytes: Some(1024000),
                palette_json: None,
                user_notes: Some("Beautiful scene at the hill".into()),
                source: "local".into(),
                created_at: "2026-11-10T00:00:00Z".into(),
            },
            GameArtItem {
                id: "art_2".into(),
                game_id: "g1".into(),
                file_path: "/fake/path/images/sprites/nell_happy.png".into(),
                path: "/fake/path/images/sprites/nell_happy.png".into(),
                file_name: "nell_happy.png".into(),
                name: "nell_happy.png".into(),
                folder: "images/sprites".into(),
                category: "sprite".into(),
                character_id: None,
                character_name: None,
                spoiler_level: 0,
                is_favorite: true,
                is_unlocked: true,
                width: Some(800),
                height: Some(1200),
                file_size_bytes: Some(512000),
                palette_json: None,
                user_notes: None,
                source: "local".into(),
                created_at: "2026-11-10T00:00:00Z".into(),
            },
        ];

        save_game_art(&conn, "g1", &items).expect("save art");
        let list = list_game_art(&conn, "g1").expect("list art");
        assert_eq!(list.len(), 2);
        // Favorites are sorted first
        assert_eq!(list[0].id, "art_2");
        assert!(list[0].is_favorite);
        assert_eq!(list[1].id, "art_1");
        assert_eq!(list[1].user_notes.as_deref(), Some("Beautiful scene at the hill"));

        // Toggle favorite
        toggle_art_favorite(&conn, "art_1", true).expect("toggle favorite");
        let updated = list_game_art(&conn, "g1").expect("list art after fav");
        let item1 = updated.iter().find(|a| a.id == "art_1").unwrap();
        assert!(item1.is_favorite);

        // Update user notes
        update_art_user_notes(&conn, "art_1", Some("Updated reader scene notes")).expect("update notes");
        let updated2 = list_game_art(&conn, "g1").expect("list art after notes");
        let item1_updated = updated2.iter().find(|a| a.id == "art_1").unwrap();
        assert_eq!(item1_updated.user_notes.as_deref(), Some("Updated reader scene notes"));

        // Delete single item
        delete_game_art(&conn, "art_2").expect("delete art");
        let remaining = list_game_art(&conn, "g1").expect("list remaining");
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].id, "art_1");
    }

    #[test]
    fn dedupe_game_art_keeps_richer_row() {
        let conn = test_db();
        for (id, fav, notes) in [("a1", 0, None::<&str>), ("a2", 1, Some("note"))] {
            conn.execute(
                "INSERT INTO game_art (id, game_id, file_path, file_name, folder, category,
                 character_id, spoiler_level, is_favorite, is_unlocked, source, created_at)
                 VALUES (?1, 'g1', '/art/bg.png', 'bg.png', 'images', 'bg', NULL, 0, ?2, 1, 'local', '2026-01-01')",
                params![id, fav],
            )
            .unwrap();
            if let Some(n) = notes {
                conn.execute("UPDATE game_art SET user_notes = ?1 WHERE id = ?2", params![n, id])
                    .unwrap();
            }
        }
        let removed = dedupe_game_art(&conn, Some("g1")).unwrap();
        assert_eq!(removed, 1);
        let left: Vec<String> = conn
            .prepare("SELECT id FROM game_art WHERE game_id = 'g1'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(left, vec!["a2".to_string()]);
    }

    fn add_art(conn: &Connection, id: &str, path: &Path, notes: Option<&str>, favorite: bool) {
        let name = path.file_name().unwrap().to_string_lossy();
        conn.execute(
            "INSERT INTO game_art (id, game_id, file_path, file_name, folder, user_notes, is_favorite, created_at)
             VALUES (?1, 'g1', ?2, ?3, 'images', ?4, ?5, '2026-01-01')",
            params![id, path.to_string_lossy(), name, notes, favorite],
        )
        .unwrap();
    }

    #[test]
    fn art_listed_twice_keeps_every_note() {
        let conn = test_db();
        let path = Path::new("/art/bg.png");
        add_art(&conn, "a1", path, Some("The harbor at night"), false);
        add_art(&conn, "a2", path, Some("Seen in chapter 2"), true);
        add_art(&conn, "a3", path, Some("Seen in chapter 2"), false);
        assert_eq!(dedupe_game_art(&conn, None).unwrap(), 2);
        let left = list_game_art(&conn, "g1").unwrap();
        assert_eq!(left.len(), 1);
        assert!(left[0].is_favorite);
        let mut notes: Vec<_> = left[0].user_notes.as_deref().unwrap().split("\n\n").collect();
        notes.sort();
        assert_eq!(notes, ["Seen in chapter 2", "The harbor at night"]);
    }

    /// Linux tells `Aria.png` from `aria.png`, and so do some drives on a Mac.
    #[test]
    fn art_whose_names_differ_only_in_capitals_is_one_file_only_where_the_drive_says_so() {
        let conn = test_db();
        let temp = tempfile::tempdir().unwrap();
        let (one, two) = (temp.path().join("Aria.png"), temp.path().join("aria.png"));
        std::fs::write(&one, "one").unwrap();
        let same_file = two.exists();
        if !same_file {
            std::fs::write(&two, "two").unwrap();
        }
        // Neither is there to be asked about, for example on a drive that isn't connected.
        let away = temp.path().join("away");
        let listed = [(&one, "a1"), (&two, "a2"), (&away.join("Bryn.png"), "b1"), (&away.join("bryn.png"), "b2")];
        for (path, id) in listed {
            add_art(&conn, id, path, Some(id), false);
        }
        dedupe_game_art(&conn, None).unwrap();
        let left = list_game_art(&conn, "g1").unwrap();
        assert_eq!(left.len(), if same_file { 3 } else { 4 });
        for (_, id) in listed {
            assert!(left.iter().any(|a| a.user_notes.as_deref().unwrap().contains(id)), "{id}");
        }

        // Reading the art again: each file keeps its own note, whichever is listed first.
        toggle_art_favorite(&conn, "b2", true).unwrap();
        let again: Vec<_> = left.iter().map(|a| GameArtItem { id: format!("{}-again", a.id), user_notes: None, ..a.clone() }).collect();
        save_game_art(&conn, "g1", &again).unwrap();
        let saved = list_game_art(&conn, "g1").unwrap();
        assert_eq!(saved.len(), left.len());
        for item in &left {
            let now = saved.iter().find(|a| a.file_path == item.file_path).unwrap();
            assert_eq!(now.user_notes, item.user_notes);
        }
    }

    /// A newer version of the art rules sorts art and links it to the cast once, when the shelf is opened.
    #[test]
    fn art_sorted_by_older_rules_is_sorted_again_once() {
        let conn = test_db();
        conn.execute("CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL)", []).unwrap();
        conn.execute(
            "INSERT INTO game_characters (id, game_id, name, role, sort_order, is_met) VALUES ('c1', 'g1', 'Mara', 'main', 1, 1)",
            [],
        )
        .unwrap();
        for (id, folder, name) in [("a1", "images/characters/mara", "mara_smile.png"), ("a2", "images/bg", "harbor.png")] {
            conn.execute(
                "INSERT INTO game_art (id, game_id, file_path, file_name, folder, category,
                 character_id, spoiler_level, is_favorite, is_unlocked, source, created_at)
                 VALUES (?1, 'g1', '/art/' || ?3, ?3, ?2, 'other', NULL, 0, 0, 1, 'local', '2026-01-01')",
                params![id, folder, name],
            )
            .unwrap();
        }
        assert_eq!(reclassify_game_art_if_stale(&conn, "g1").unwrap(), 2);
        let art = |id: &str| -> (String, Option<String>) {
            let row = |r: &rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?));
            conn.query_row("SELECT category, character_id FROM game_art WHERE id = ?1", params![id], row).unwrap()
        };
        assert_eq!(art("a1"), ("sprite".into(), Some("c1".into())));
        assert_eq!(art("a2"), ("bg".into(), None));

        conn.execute("UPDATE game_art SET category = 'other'", []).unwrap();
        assert_eq!(reclassify_game_art_if_stale(&conn, "g1").unwrap(), 0);
    }
}
