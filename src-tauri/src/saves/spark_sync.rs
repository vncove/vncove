//! iCloud save synchronization compatible with Spark VN Reader (iOS/iPadOS).
//!
//! Spark on iOS accesses iCloud Drive via the Files app or ubiquitous documents:
//! `iCloud Drive/Spark/<Game Title>/saves/` or `iCloud~com~ai~devl~Spark/Documents/Saves/<Game>/`
//! This module provides bidirectional synchronization, discovery of games from
//! iCloud saves, and automated library pulling with direct itch build downloading.

use std::path::{Path, PathBuf};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zip::ZipArchive;

use crate::db::Game;
use crate::downloads::{self, Cancel, Staging};
use crate::game_files::GameFiles;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparkSyncStatus {
    pub icloud_detected: bool,
    pub detected_path: Option<String>,
    pub remote_save_count: usize,
    pub local_save_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparkSyncResult {
    pub pulled: usize,
    pub pushed: usize,
    pub conflicts: usize,
    pub unresolved: usize,
    pub unchanged: usize,
    /// Slots a restore removed here, which stay in Spark until the reader asks for them.
    pub held_back: usize,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ICloudSparkGameCandidate {
    pub folder_name: String,
    pub title: String,
    pub engine: String,
    pub save_count: usize,
    pub latest_save_time: Option<String>,
    pub itch_url: Option<String>,
    pub already_in_library: bool,
    pub is_installed: bool,
    pub local_game_id: Option<String>,
    pub has_screenshot: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ICloudDownloadProgress {
    pub folder_name: String,
    pub title: String,
    pub percent: u32,
    pub message: String,
    /// Whether it can still be stopped.
    pub can_cancel: bool,
}

impl ICloudDownloadProgress {
    pub fn new(folder_name: &str, title: String, percent: u32, message: &str) -> Self {
        Self { folder_name: folder_name.into(), title, percent, message: message.into(), can_cancel: percent < UNPACKING }
    }
}

/// VNCove's own note on a title that has only saves.
pub const ONLY_SAVES_NOTE: &str = "iCloud saves connected. Download the game files to play on desktop.";

/// A title as it was pulled from a Spark folder. Its saves are here even when the game couldn't be
/// downloaded.
pub struct Pulled {
    pub game: Game,
    /// Whether the game itself was asked for and there is an address to get it from.
    pub download: Option<Result<(), String>>,
}

/// What copying from Spark did, for the import window.
#[derive(Debug, Default, Serialize)]
pub struct PullReport {
    /// Titles whose saves were copied.
    pub copied: usize,
    /// Games that were downloaded.
    pub downloaded: usize,
    /// The IDs of the titles that are new in the library.
    pub added: Vec<String>,
    pub failed: Vec<PullFailure>,
    /// The reader stopped it, and the titles after that weren't touched.
    pub cancelled: bool,
}

#[derive(Debug, PartialEq, Serialize)]
pub struct PullFailure {
    pub title: String,
    /// The saves are copied, and only the game is missing.
    pub saves_copied: bool,
    pub reason: String,
}

impl PullReport {
    /// `saved` is where the library keeps what was pulled for `linked`, or for no title yet.
    pub fn note_added(&mut self, linked: Option<&str>, saved: &Game) {
        if linked != Some(saved.id.as_str()) {
            self.added.push(saved.id.clone());
        }
    }

    /// `download` is what [`Pulled`] says, or the reason why the saves weren't copied.
    pub fn add(&mut self, title: String, download: Result<Option<Result<(), String>>, String>) {
        let (saves_copied, reason) = match download {
            Err(reason) => (false, Some(reason)),
            Ok(Some(Err(reason))) => (true, Some(reason)),
            Ok(Some(Ok(()))) => {
                self.downloaded += 1;
                (true, None)
            }
            Ok(None) => (true, None),
        };
        self.copied += usize::from(saves_copied);
        self.failed.extend(reason.map(|reason| PullFailure { title, saves_copied, reason }));
    }
}

/// Whether the button for all titles is about this one. “Copy saves only” counts the titles that are
/// new to the library.
pub fn pulls_with_all(candidate: &ICloudSparkGameCandidate, download_builds: bool) -> bool {
    !candidate.already_in_library || (download_builds && !candidate.is_installed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavePlaytimeInfo {
    pub runtime_secs: i64,
    pub timestamp_secs: i64,
    pub slot_name: String,
    pub save_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudReconcileResult {
    pub games_updated: usize,
    pub total_seconds_synced: i64,
    pub sessions_created: usize,
    pub message: String,
}

/// Words that a title writes in lowercase unless they start or end it.
const SMALL_WORDS: &[&str] = &[
    "a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "nor", "of", "on", "or", "the", "to", "vs",
    "with",
];

/// The words that `CamelCase` runs together: `TheMP3Room13` is The, MP3, Room, 13.
fn camel_words(run: &str) -> Vec<String> {
    let chars: Vec<char> = run.chars().collect();
    let mut words = vec![String::new()];
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 {
            let before = chars[i - 1];
            let lower_next = chars.get(i + 1).is_some_and(|next| next.is_lowercase());
            let starts_word = c.is_uppercase()
                && (before.is_lowercase() || lower_next && (before.is_uppercase() || before.is_ascii_digit()));
            // `Chapter2` has a number; `MP3` and the version `v2` are one word.
            let version = words.last().is_some_and(|word| word == "v");
            if starts_word || c.is_ascii_digit() && before.is_lowercase() && !version {
                words.push(String::new());
            }
        }
        words.last_mut().expect("never empty").push(c);
    }
    words
}

/// A title for a Spark folder name such as `SongOfTheTides`. A name with a space or `_` is left as
/// it is: `_` may stand for a `/`, `\` or `:`, and reading it as a space would name another title.
pub fn folder_to_title(name: &str) -> String {
    let name = name.trim();
    if name.contains([' ', '_']) {
        return name.to_string();
    }
    let mut words = camel_words(name);
    let last = words.len().saturating_sub(1);
    for word in words.iter_mut().take(last).skip(1) {
        let lower = word.to_lowercase();
        if SMALL_WORDS.contains(&lower.as_str()) && word.chars().skip(1).all(char::is_lowercase) {
            *word = lower;
        }
    }
    words.join(" ")
}

/// The name of the folder that a sync makes for a title.
fn folder_name(title: &str) -> String {
    let name: String = title.chars().map(|c| if matches!(c, '/' | '\\' | ':') { '_' } else { c }).collect();
    if matches!(name.trim(), "" | "." | "..") { "_".into() } else { name }
}

/// How an earlier version read a `CamelCase` folder, so that a title it made still finds it.
fn spaced_at_capitals(name: &str) -> String {
    let mut spaced = String::new();
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_uppercase() {
            spaced.push(' ');
        }
        spaced.push(c);
    }
    spaced.replace(" V N", " VN")
}

/// How directly a Spark folder is named for a title, the lowest number best. It is the title, the
/// name a sync writes for it, or a `CamelCase` name, which has no space or `_`, that reads as it.
fn folder_fit(folder: &str, title: &str) -> Option<u8> {
    let title = title.trim().to_lowercase();
    let is = |name: &str| name.to_lowercase() == title;
    if title.is_empty() {
        None
    } else if is(folder) || folder.to_lowercase() == folder_name(&title) {
        Some(0)
    } else if is(&folder_to_title(folder)) {
        Some(1)
    } else {
        (!folder.contains([' ', '_']) && is(&spaced_at_capitals(folder))).then_some(2)
    }
}

/// `folder_fit`, unless the folder names a different title in the library just as directly.
/// Saves move both ways, so a folder two titles could claim belongs to neither.
fn own_folder<'a>(folder: &str, title: &str, mut library: impl Iterator<Item = &'a str>) -> Option<u8> {
    let fit = folder_fit(folder, title)?;
    let lower = title.trim().to_lowercase();
    let contested = library.any(|other| {
        other.trim().to_lowercase() != lower && folder_fit(folder, other).is_some_and(|theirs| theirs <= fit)
    });
    (!contested).then_some(fit)
}

fn folder_names(files: &GameFiles, root: &Path) -> Vec<String> {
    let mut names: Vec<_> = files.items(root).into_iter().filter(|item| item.is_dir()).map(|item| item.name()).collect();
    names.sort();
    names
}

/// The one folder that a title syncs with, if it has one.
fn best_folder<'a>(folders: &'a [String], title: &str, library: &[String]) -> Option<&'a String> {
    folders
        .iter()
        .filter_map(|folder| Some((own_folder(folder, title, library.iter().map(String::as_str))?, folder)))
        .min_by_key(|(fit, _)| *fit)
        .map(|(_, folder)| folder)
}

/// The library title that syncs with a Spark folder.
pub fn find_library_match<'a>(games: &'a [Game], root: &Path, folder: &str) -> Option<&'a Game> {
    let folders = folder_names(&GameFiles::default().and(root), root);
    let library: Vec<String> = games.iter().map(|game| game.title.clone()).collect();
    let mut fitting = games.iter().filter(|game| folder_fit(folder, &game.title).is_some());
    fitting.find(|game| best_folder(&folders, &game.title, &library).is_some_and(|best| best == folder))
}

/// The title for a folder that no library title syncs with. It has to lead back to this folder, so
/// it is the folder's own name when another folder is the better one for the words it reads as.
fn new_title(folders: &[String], folder: &str) -> String {
    let title = folder_to_title(folder);
    if best_folder(folders, &title, &[]).is_some_and(|best| best == folder) { title } else { folder.to_string() }
}

/// Resolve the directory under the Spark iCloud root that contains the save files for a game.
/// Only a folder named for `title`, and for no other title in `library`, is used; otherwise this is
/// where a folder named after the title would go. If a `saves/` subdirectory exists, it prefers that.
pub fn resolve_spark_game_saves_dir(spark_root: &Path, title: &str, library: &[String]) -> PathBuf {
    let files = GameFiles::default().and(spark_root);
    match best_folder(&folder_names(&files, spark_root), title, library) {
        Some(folder) => save_folder(&files, spark_root.join(folder)),
        None => spark_root.join(folder_name(title)),
    }
}

/// Refuse a title that would sync with the same folder as another one in `library`: their saves
/// would mix.
pub fn check_own_folder(game: &Game, library: &[Game]) -> Result<(), String> {
    let folder = |game: &Game| folder_name(&game.title.trim().to_lowercase());
    let own = folder(game);
    match library.iter().find(|other| other.id != game.id && other.engine == "renpy" && folder(other) == own) {
        Some(_) => Err(format!(
            "Another title in your library has the same sync folder as “{}”, so their saves would mix. Rename one of the two, then try again.",
            game.title
        )),
        None => Ok(()),
    }
}

/// An unavailable selected folder must never silently fall back to iCloud.
pub fn sync_root(custom_path: Option<String>) -> Result<Option<PathBuf>, String> {
    match custom_path {
        Some(chosen) => Ok(Some(chosen_folder(chosen)?.path)),
        None => Ok(detect_spark_icloud_dir()),
    }
}

/// Where VNCove looks for the titles in the sync folder that the reader chose.
#[derive(Debug, PartialEq, Serialize)]
pub struct SyncFolder {
    pub path: PathBuf,
    /// It is not the chosen folder itself, but the `Saves` in it.
    pub is_inner: bool,
    /// The `Saves` in the chosen folder has saves too, which VNCove does not see.
    pub unseen: Option<PathBuf>,
}

/// If the reader picked the folder around Spark's `Saves`, this is `Saves`. But a folder that has
/// titles with saves is always used itself, so that VNCove doesn't lose sight of them.
pub fn chosen_folder(chosen: String) -> Result<SyncFolder, String> {
    let root = PathBuf::from(chosen);
    let files = GameFiles::default().and(&root);
    if !root.is_absolute() || !files.is_dir(&root) {
        return Err("Sync folder unavailable. Check the folder in Settings.".into());
    }
    let is_save = |name: String| {
        // One that iCloud hasn't downloaded can be named `.1-1-LT1.save.icloud`.
        let name = name.to_ascii_lowercase();
        let name = name.strip_suffix(".icloud").map_or(name.as_str(), |name| name.trim_start_matches('.'));
        name.ends_with(".save") || name == "persistent"
    };
    // A folder that can't be read may have some.
    let has_saves = |dir: &Path| files.list(dir).map_or(true, |items| items.iter().any(|item| is_save(item.name())));
    let has_titles = |dir: &Path, except: &[&str]| {
        files.list(dir).map_or(true, |titles| {
            titles.iter().any(|title| {
                let is_title = title.is_dir() && !except.contains(&title.name().to_ascii_lowercase().as_str());
                is_title && has_saves(&save_folder(&files, title.path()))
            })
        })
    };
    // One that has saves right in it belongs to a single title called Saves.
    let is_around_titles = |dir: &PathBuf| files.is_dir(dir) && save_folder(&files, dir.clone()) == *dir && !has_saves(dir);
    let inner = [root.join("Saves"), root.join("Documents").join("Saves")].into_iter().find(is_around_titles);
    Ok(match inner {
        Some(inner) if has_titles(&root, &["saves", "documents"]) => {
            let unseen = has_titles(&inner, &[]).then_some(inner);
            SyncFolder { path: root, is_inner: false, unseen }
        }
        Some(inner) => SyncFolder { path: inner, is_inner: true, unseen: None },
        None => SyncFolder { path: root, is_inner: false, unseen: None },
    })
}

/// Whether two titles are one by the rules for a folder in Spark, so that signs count: “Tides+” isn't
/// “Tides”.
pub fn same_title(a: &str, b: &str) -> bool {
    folder_fit(a, b).is_some() || folder_fit(b, a).is_some()
}

fn save_folder(files: &GameFiles, path: PathBuf) -> PathBuf {
    let nested = path.join("saves");
    if files.is_dir(&nested) { nested } else { path }
}

/// Check if a game directory has an actual installed executable or scripts.
pub fn is_game_installed(game_path: &Path) -> bool {
    let files = GameFiles::title(game_path);
    if !files.exists(game_path) {
        return false;
    }
    if !crate::cores::host::find_app_bundles(game_path).is_empty()
        || files.exists(&game_path.join("renpy.sh"))
        || crate::cores::host::find_windows_exe(game_path).is_some()
    {
        return true;
    }
    files.items(&game_path.join("game")).iter().map(|item| item.name()).any(|name| name != "saves" && !crate::cores::renpy::is_added_by_vncove(&name))
}

/// Find all potential Spark saves directories across ubiquitous containers and CloudDocs.
#[allow(clippy::disallowed_methods, reason = "looks for iCloud’s own folders in the reader’s home")]
pub fn find_spark_saves_roots() -> Vec<PathBuf> {
    #[allow(unused_mut)]
    let mut roots = Vec::new();
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::sandbox::reader_folder("HOME") {
            let base = home.join("Library").join("Mobile Documents");
            // 1. Spark ubiquitous container (preferred)
            let spark_bundle = base.join("iCloud~com~ai~devl~Spark").join("Documents").join("Saves");
            if spark_bundle.exists() {
                roots.push(spark_bundle);
            }
            // 2. Standard CloudDocs
            let clouddocs = base.join("com~apple~CloudDocs");
            if clouddocs.exists() {
                for name in ["Spark", "Spark - Ren'Py Novels", "RenPy"] {
                    let p = clouddocs.join(name);
                    if p.exists() {
                        roots.push(p);
                    }
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(userprofile) = crate::sandbox::reader_folder("USERPROFILE") {
            let icloud = userprofile.join("iCloudDrive").join("Spark");
            if icloud.exists() {
                roots.push(icloud);
            }
        }
    }

    roots
}

/// Detect the default Spark folder in iCloud Drive.
#[allow(clippy::disallowed_methods, reason = "looks for iCloud’s own folder in the reader’s home")]
pub fn detect_spark_icloud_dir() -> Option<PathBuf> {
    let roots = find_spark_saves_roots();
    if let Some(r) = roots.into_iter().next() {
        return Some(r);
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = crate::sandbox::reader_folder("HOME") {
            let clouddocs = home
                .join("Library")
                .join("Mobile Documents")
                .join("com~apple~CloudDocs");
            if clouddocs.exists() {
                return Some(clouddocs.join("Spark"));
            }
        }
    }
    None
}

/// Extract screenshot PNG bytes from a Ren'Py `.save` archive if present.
pub fn extract_screenshot_from_save(files: &GameFiles, save_path: &Path) -> Option<Vec<u8>> {
    let file = files.open(save_path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;
    let entry = archive.by_name("screenshot.png").ok()?;
    crate::scanner::read_capped(entry, super::MAX_THUMBNAIL)
}

/// Quickly check if a Ren'Py `.save` archive contains screenshot.png without reading its full bytes.
pub fn has_screenshot_in_save(files: &GameFiles, save_path: &Path) -> bool {
    let Ok(file) = files.open(save_path) else { return false };
    let Ok(mut archive) = ZipArchive::new(file) else { return false };
    let found = archive.by_name("screenshot.png").is_ok();
    found
}

/// Extract runtime and timestamp metadata from a Ren'Py `.save` archive or `-LT1save` sidecar.
pub fn extract_playtime_from_save(files: &GameFiles, save_path: &Path) -> Option<SavePlaytimeInfo> {
    let slot_name = save_path.file_name()?.to_string_lossy().to_string();

    // 1. Check for LT1 sidecar JSON next to file (e.g. 1-1-LT1save or 1-1_LT1save)
    let parent = save_path.parent();
    let stem = save_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if let Some(dir) = parent {
        for side in [
            format!("{stem}-LT1save"),
            format!("{stem}_LT1save"),
            format!("{slot_name}-LT1save"),
        ] {
            let side_path = dir.join(&side);
            if let Some(v) = files.open(&side_path).ok().and_then(super::read_save_json) {
                if let Some(rt) = json_runtime_secs(&v) {
                    let ctime = json_ctime_secs(&v, file_mtime_secs(files, &side_path));
                    let save_name = json_save_name(&v);
                    return Some(SavePlaytimeInfo {
                        runtime_secs: rt,
                        timestamp_secs: ctime,
                        slot_name,
                        save_name,
                    });
                }
            }
        }
    }

    // 2. Read inside ZIP / .save archive
    let file = files.open(save_path).ok()?;
    let mut archive = ZipArchive::new(file).ok()?;

    let names: Vec<String> = archive.file_names().map(|n| n.map(|n| n.to_ascii_lowercase()).unwrap_or_default()).collect();
    let find = |wanted: fn(&str) -> bool| names.iter().position(|n| wanted(n));
    let index = find(|n| n == "json").or_else(|| find(|n| n == "extra_info")).or_else(|| find(|n| n.ends_with(".json")))?;
    let v = super::read_save_json(archive.by_index(index).ok()?)?;
    if let Some(rt) = json_runtime_secs(&v) {
        let ctime = json_ctime_secs(&v, file_mtime_secs(files, save_path));
        let save_name = json_save_name(&v);
        return Some(SavePlaytimeInfo {
            runtime_secs: rt,
            timestamp_secs: ctime,
            slot_name,
            save_name,
        });
    }

    None
}

fn file_mtime_secs(files: &GameFiles, p: &Path) -> i64 {
    files.metadata(p)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or_else(|| Utc::now().timestamp())
}

fn json_runtime_secs(v: &serde_json::Value) -> Option<i64> {
    for key in ["_game_runtime", "playtime", "play_time", "runtime"] {
        if let Some(n) = v.get(key).and_then(|x| x.as_f64()) {
            if n > 0.0 {
                return Some(n.round() as i64);
            }
        }
        if let Some(n) = v.get(key).and_then(|x| x.as_i64()) {
            if n > 0 {
                return Some(n);
            }
        }
    }
    None
}

fn json_ctime_secs(v: &serde_json::Value, fallback_mtime: i64) -> i64 {
    for key in ["_ctime", "ctime", "timestamp", "date"] {
        if let Some(n) = v.get(key).and_then(|x| x.as_f64()) {
            if n > 1_000_000_000.0 {
                return n.round() as i64;
            }
        }
        if let Some(n) = v.get(key).and_then(|x| x.as_i64()) {
            if n > 1_000_000_000 {
                return n;
            }
        }
    }
    fallback_mtime
}

fn json_save_name(v: &serde_json::Value) -> Option<String> {
    v.get("_save_name")
        .or_else(|| v.get("save_name"))
        .or_else(|| v.get("name"))
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

/// Scan a Spark or cloud save directory to discover the save with the highest runtime.
pub fn scan_highest_cloud_playtime(files: &GameFiles, remote_dir: &Path) -> Option<SavePlaytimeInfo> {
    let dirs = [remote_dir.to_path_buf(), remote_dir.join("saves"), remote_dir.join("sync")];
    let is_save = |name: &str| {
        let lower = name.to_ascii_lowercase();
        !lower.contains(".conflict_")
            && (lower.ends_with(".save") || lower.ends_with("-lt1save") || lower.ends_with("_lt1save"))
    };
    dirs.iter()
        .flat_map(|dir| files.items(dir))
        .filter(|item| item.is_file() && is_save(&item.name()))
        .filter_map(|item| extract_playtime_from_save(files, &item.path()))
        .max_by_key(|info| (info.runtime_secs, info.timestamp_secs))
}

/// The journal label for reading time imported from the active sync destination.
pub fn sync_source_label(custom_path: Option<&str>) -> &'static str {
    if custom_path.is_some() { "external folder" } else { "Spark iOS iCloud" }
}

/// Synchronize reading time from a Spark/cloud directory into SQLite.
/// If `cloud_runtime > game.play_time_secs`, creates a `ReadingSession` for the delta and updates the game.
pub fn sync_game_cloud_playtime(
    conn: &rusqlite::Connection,
    game_id: &str,
    spark_dir: &Path,
    source: &str,
) -> Result<Option<crate::db::ReadingSession>, String> {
    use chrono::TimeZone;

    let game = match crate::db::get_game(conn, game_id).map_err(|e| e.to_string())? {
        Some(g) => g,
        None => return Err(format!("Game not found: {game_id}")),
    };

    let highest = match scan_highest_cloud_playtime(&GameFiles::default().and(spark_dir), spark_dir) {
        Some(h) => h,
        None => return Ok(None),
    };

    if highest.runtime_secs <= game.play_time_secs {
        return Ok(None);
    }

    let delta_secs = highest.runtime_secs - game.play_time_secs;
    if delta_secs <= 0 {
        return Ok(None);
    }

    let end_ts = Utc
        .timestamp_opt(highest.timestamp_secs, 0)
        .single()
        .unwrap_or_else(Utc::now);
    let start_ts = end_ts - chrono::Duration::seconds(delta_secs);

    let norm_slot = normalize_slot_key(&highest.slot_name);
    let slot_label = human_slot_label(&norm_slot);
    let note = if let Some(ref sname) = highest.save_name {
        format!("Synced from {source} ({slot_label} · {sname})")
    } else {
        format!("Synced from {source} ({slot_label})")
    };

    let session = crate::db::ReadingSession {
        id: Uuid::new_v4().to_string(),
        game_id: game_id.to_string(),
        started_at: start_ts.to_rfc3339(),
        ended_at: end_ts.to_rfc3339(),
        duration_secs: delta_secs,
        notes: Some(note),
    };

    let end_rfc3339 = end_ts.to_rfc3339();
    conn.execute(
        "UPDATE games SET play_time_secs = ?1, last_played = CASE WHEN last_played IS NULL OR ?2 > last_played THEN ?2 ELSE last_played END WHERE id = ?3",
        rusqlite::params![highest.runtime_secs, end_rfc3339, game_id],
    )
    .map_err(|e| format!("Failed to update game playtime: {e}"))?;

    crate::db::log_reading_session(conn, &session)
        .map_err(|e| format!("Failed to log reading session: {e}"))?;

    Ok(Some(session))
}

/// Add the reading time that the saves in the sync folder show, for one title or for all.
pub fn reconcile_reading_time(
    conn: &rusqlite::Connection,
    root: &Path,
    game_id: Option<&str>,
    source: &str,
) -> Result<CloudReconcileResult, String> {
    let games = crate::db::get_all_games(conn).map_err(|e| e.to_string())?;
    let library: Vec<String> = games.iter().map(|game| game.title.clone()).collect();
    let (mut games_updated, mut total_seconds_synced) = (0, 0);
    let wanted = |game: &&Game| game.engine == "renpy" && game_id.is_none_or(|id| id == game.id);
    for game in games.iter().filter(wanted) {
        let dir = resolve_spark_game_saves_dir(root, &game.title, &library);
        if !GameFiles::default().and(root).is_dir(&dir) || check_own_folder(game, &games).is_err() {
            continue;
        }
        match sync_game_cloud_playtime(conn, &game.id, &dir, source) {
            Ok(Some(session)) => {
                games_updated += 1;
                total_seconds_synced += session.duration_secs;
            }
            Ok(None) => {}
            Err(e) => eprintln!("Failed to sync cloud playtime for {}: {e}", game.title),
        }
    }
    let message = if games_updated > 0 {
        let minutes = ((total_seconds_synced + 30) / 60).max(1);
        let titles = if games_updated == 1 { "title" } else { "titles" };
        format!("Synced {minutes}m of reading time from synced saves across {games_updated} {titles}.")
    } else {
        "All cloud saves are up to date. No new reading time found.".into()
    };
    Ok(CloudReconcileResult { games_updated, total_seconds_synced, sessions_created: games_updated, message })
}

/// Scan the iCloud save directory for game folders and check against existing library games.
pub fn scan_icloud_candidates(existing_games: &[Game], root: &Path) -> Vec<ICloudSparkGameCandidate> {
    let mut candidates = Vec::new();

    let files = GameFiles::default().and(root);
    let folders = folder_names(&files, root);
    for folder in files.items(root).into_iter().filter(|item| item.is_dir()) {
        let folder_name = folder.name();
        if folder_name.starts_with('.') || folder_name.eq_ignore_ascii_case("sync") {
            continue;
        }

        let title = new_title(&folders, &folder_name);
        let mut save_count = 0;
        let mut latest_mtime: u64 = 0;
        let mut has_screenshot = false;

        for item in files.items(&save_folder(&files, folder.path())) {
            let lower = item.name().to_ascii_lowercase();
            if !lower.ends_with(".save") && lower != "persistent" {
                continue;
            }
            save_count += 1;
            let mtime = item.metadata().and_then(|m| m.modified()).ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_secs());
            latest_mtime = latest_mtime.max(mtime);
            has_screenshot = has_screenshot
                || lower.ends_with(".save") && has_screenshot_in_save(&files, &item.path());
        }

        if save_count == 0 { continue; }
        let existing = find_library_match(existing_games, root, &folder_name);

        let already_in_library = existing.is_some();
        let is_installed = existing.map(|g| is_game_installed(Path::new(&g.path))).unwrap_or(false);
        let local_game_id = existing.map(|g| g.id.clone());

        let latest_save_time = if latest_mtime > 0 {
            use chrono::TimeZone;
            Utc.timestamp_opt(latest_mtime as i64, 0)
                .single()
                .map(|d| d.to_rfc3339())
        } else {
            None
        };

        candidates.push(ICloudSparkGameCandidate {
            folder_name: folder_name.clone(),
            title,
            engine: "renpy".into(),
            save_count,
            latest_save_time,
            // Only an address the reader saved for this title.
            itch_url: existing.and_then(|g| g.itch_url.clone()).filter(|url| !url.is_empty()),
            already_in_library,
            is_installed,
            local_game_id,
            has_screenshot,
        });
    }

    candidates.sort_by(|a, b| a.title.cmp(&b.title));
    candidates
}

/// The first `max` bytes of `s`, or less when that would split a character.
fn prefix(s: &str, max: usize) -> &str {
    let mut end = max.min(s.len());
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// A plain ZIP file name from the name a download page gives, with no folder parts.
fn download_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .collect();
    let clean = clean.trim().trim_matches('.');
    if clean.is_empty() || clean.len() > 200 {
        "game_build.zip".into()
    } else {
        clean.into()
    }
}

/// Resolve the direct download URL for a game on itch.io.
pub async fn resolve_itch_direct_download(page_url: &str) -> Result<(String, String), String> {
    let page = crate::net::itch_url(page_url)?;
    let page_url = page.as_str();
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36 VNCove/0.1")
        .timeout(std::time::Duration::from_secs(30))
        .redirect(crate::net::redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;

    let resp = client
        .get(page_url)
        .send()
        .await
        .map_err(|e| format!("Failed to reach itch page: {e}"))?;

    let cookie = resp
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .map(|s| s.split(';').next().unwrap_or("").to_string())
        .unwrap_or_default();

    let html = crate::net::read_page(resp).await?;

    let csrf = {
        let mut found = String::new();
        if let Some(pos) = html.find("csrf_token") {
            let slice = prefix(&html[pos..], 200);
            if let Some(val_pos) = slice.find("value=\"") {
                let rest = &slice[val_pos + 7..];
                if let Some(end) = rest.find('"') {
                    found = rest[..end].to_string();
                }
            }
        }
        found
    };

    let mut uploads: Vec<(String, String)> = Vec::new();
    let mut search_idx = 0;
    while let Some(up_idx) = html[search_idx..].find("data-upload_id=\"") {
        let abs_pos = search_idx + up_idx + 16;
        let rest = &html[abs_pos..];
        if let Some(end_quote) = rest.find('"') {
            let uid = rest[..end_quote].to_string();
            let context = prefix(rest, 300);
            let filename = if let Some(t_idx) = context.find("title=\"") {
                let t_rest = &context[t_idx + 7..];
                if let Some(t_end) = t_rest.find('"') {
                    t_rest[..t_end].to_string()
                } else {
                    String::new()
                }
            } else {
                String::new()
            };
            if !uploads.iter().any(|(id, _)| id == &uid) {
                uploads.push((uid, filename));
            }
            search_idx = abs_pos + end_quote;
        } else {
            break;
        }
    }

    if uploads.is_empty() {
        return Err("No downloadable game packages found on itch page".into());
    }

    #[cfg(target_os = "macos")]
    let chosen = uploads.iter().find(|(_, name)| {
        let n = name.to_lowercase();
        n.contains("mac") || n.contains("osx")
    }).or_else(|| {
        uploads.iter().find(|(_, name)| {
            let n = name.to_lowercase();
            n.contains("pc") || n.contains("win") || n.ends_with(".zip")
        })
    }).unwrap_or(&uploads[0]);

    #[cfg(target_os = "windows")]
    let chosen = uploads.iter().find(|(_, name)| {
        let n = name.to_lowercase();
        n.contains("pc") || n.contains("win") || n.ends_with(".zip")
    }).unwrap_or(&uploads[0]);

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let chosen = uploads.iter().find(|(_, name)| {
        let n = name.to_lowercase();
        n.contains("linux") || n.contains("pc") || n.ends_with(".zip")
    }).unwrap_or(&uploads[0]);

    let upload_id = &chosen.0;
    let filename = if chosen.1.is_empty() {
        format!("game_build_{upload_id}.zip")
    } else {
        chosen.1.clone()
    };

    let post_url = format!("{}/file/{}?source=view_game&as_props=1", page_url.trim_end_matches('/'), upload_id);
    let mut req = client.post(&post_url)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Referer", page_url)
        .form(&[("csrf_token", &csrf)]);

    if !cookie.is_empty() {
        req = req.header("Cookie", &cookie);
    }

    let post_resp = req.send().await.map_err(|e| format!("Request to itch file endpoint failed: {e}"))?;
    let json_text = crate::net::read_page(post_resp).await?;

    let parsed: serde_json::Value = serde_json::from_str(&json_text)
        .map_err(|e| format!("Failed to parse itch response: {e}"))?;

    let dl_url = parsed.get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("No download URL returned by itch: {json_text}"))?;

    Ok((dl_url.to_string(), filename))
}

/// From here on the progress is about unpacking, which can't be stopped.
pub const UNPACKING: u32 = 88;

/// Download a zip archive from a direct URL and unpack it into library_dir. The reader can stop the
/// download, but not the unpacking.
#[allow(clippy::disallowed_methods, reason = "downloads to a new folder of VNCove’s own")]
pub async fn download_and_extract_game<F>(
    dl_url: &str,
    filename: &str,
    app_data: &Path,
    library_dir: &Path,
    cancel: &Cancel,
    mut on_progress: F,
) -> Result<PathBuf, String>
where
    F: FnMut(u32, &str),
{
    let dl_url = crate::net::public_url(dl_url)?;
    if dl_url.scheme() != "https" {
        return Err("The download link is not secure (HTTPS).".into());
    }
    on_progress(5, "Connecting to download server…");
    let client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(30))
        .redirect(crate::net::redirect_policy())
        .build()
        .map_err(|e| e.to_string())?;

    // Removed with its contents when this function returns, including on failure.
    let staging = Staging::new(app_data)?;
    let temp_zip = staging.path().join(download_file_name(filename));
    let file = std::fs::File::create(&temp_zip).map_err(|e| e.to_string())?;
    let mb = |bytes: u64| bytes as f64 / (1024.0 * 1024.0);
    downloads::fetch(&client, dl_url, file, cancel, |arrived, total| match total {
        Some(total) => {
            let percent = (arrived as f64 / total as f64 * 80.0).min(80.0) as u32 + 5;
            on_progress(percent, &format!("Downloading: {:.1}MB / {:.1}MB", mb(arrived), mb(total)));
        }
        None => on_progress(40, &format!("Downloading: {:.1}MB", mb(arrived))),
    })
    .await?;
    #[cfg(any(target_os = "macos", windows))]
    crate::cores::host::mark_downloaded(&temp_zip);

    on_progress(UNPACKING, "Extracting game package…");

    let imported = crate::scanner::import_zip(&temp_zip, library_dir, |_| {})?;
    drop(staging);

    on_progress(96, "Configuring launch permissions…");
    crate::cores::host::repair_launch_permissions(&imported.game_root);

    on_progress(100, "Ready!");
    Ok(imported.game_root)
}

/// Pull an iCloud game into the local VNCove library. `linked` is the library title that the folder
/// matches, and gives the title and itch.io address.
/// With `build` and an itch.io address, it also downloads and unpacks the game, until `build` stops it.
/// Then copies all saves from iCloud into `<game_dir>/game/saves/`. If the reader stops the download,
/// nothing is copied either, and the error is `downloads::CANCELLED`.
pub async fn pull_icloud_game_with_options<F>(
    root: &Path,
    folder_name: &str,
    library_dir: &Path,
    app_data: &Path,
    build: Option<&Cancel>,
    linked: Option<&Game>,
    mut on_progress: F,
) -> Result<Pulled, String>
where
    F: FnMut(u32, &str),
{
    if Path::new(folder_name).file_name() != Some(std::ffi::OsStr::new(folder_name)) {
        return Err("Choose a game folder inside the sync folder.".into());
    }
    let sync = GameFiles::default().and(root);
    let source_dir = save_folder(&sync, root.join(folder_name));
    if !sync.is_dir(&source_dir) {
        return Err(format!("Could not find the save folder for {folder_name}"));
    }

    let title = linked.map_or_else(|| new_title(&folder_names(&sync, root), folder_name), |game| game.title.clone());
    let library = GameFiles::default().and(library_dir);
    let id = Uuid::new_v4().to_string();
    let itch_url = linked.and_then(|game| game.itch_url.clone()).filter(|url| !url.is_empty());

    let stub = || {
        let safe_name = title.chars().map(|c| if c.is_alphanumeric() || c == ' ' { c } else { '_' }).collect::<String>();
        let stub = library_dir.join(&safe_name);
        library.create_dir_all(&stub).map_err(|e| e.to_string())?;
        Ok::<_, String>(stub)
    };
    let mut download = None;
    let final_game_dir = if let Some((url, cancel)) = itch_url.as_deref().zip(build) {
        on_progress(2, "Resolving download packages…");
        let fetched = match cancel.unless(resolve_itch_direct_download(url)).await {
            Ok((dl_url, filename)) => {
                download_and_extract_game(&dl_url, &filename, app_data, library_dir, cancel, &mut on_progress).await
            }
            Err(e) => Err(e),
        };
        match fetched {
            Err(e) if e == downloads::CANCELLED => return Err(e),
            Ok(extracted) => {
                download = Some(Ok(()));
                extracted
            }
            Err(e) => {
                on_progress(90, &format!("Could not download the game ({e}). Copying its saves…"));
                download = Some(Err(e));
                stub()?
            }
        }
    } else {
        stub()?
    };

    // Copy saves into the game's saves directory
    on_progress(97, "Connecting iCloud saves…");
    let target_saves_dir = final_game_dir.join("game").join("saves");
    let files = GameFiles::title(&final_game_dir).and_all(sync);
    files.create_dir_all(&target_saves_dir).map_err(|e| e.to_string())?;

    let mut cover_image: Option<String> = None;
    for item in files.list(&source_dir).map_err(|e| e.to_string())? {
        let (path, name) = (item.path(), item.name());
        if !item.is_file() || !is_live_slot_name(&name) {
            continue;
        }
        copy_preserving_previous(&files, &path, &target_saves_dir.join(&name), "local")?;
        if cover_image.is_none() && name.to_ascii_lowercase().ends_with(".save") {
            if let Some(bytes) = extract_screenshot_from_save(&files, &path) {
                let covers_dir = app_data.join("covers");
                let own = GameFiles::default().and(&covers_dir);
                // `isSaveScreenshot` in src/utils/cover.ts knows it by this name, and hides it with the save previews.
                let cover_file = covers_dir.join(format!("{id}.png"));
                if own.create_dir_all(&covers_dir).and_then(|()| own.write(&cover_file, &bytes)).is_ok() {
                    cover_image = Some(cover_file.to_string_lossy().into_owned());
                }
            }
        }
    }

    let installed = is_game_installed(&final_game_dir);
    let notes = if installed {
        Some("Downloaded & installed with Spark iOS iCloud saves".into())
    } else {
        Some(ONLY_SAVES_NOTE.into())
    };

    let initial_runtime = scan_highest_cloud_playtime(&files, &target_saves_dir)
        .or_else(|| scan_highest_cloud_playtime(&files, &source_dir))
        .map(|h| h.runtime_secs)
        .unwrap_or(0);

    let game = Game {
        id,
        title,
        path: final_game_dir.to_string_lossy().into_owned(),
        engine: "renpy".into(),
        cover_image,
        vndb_id: None,
        status: "reading".into(),
        dev_status: "unknown".into(),
        rating: None,
        notes,
        date_added: Utc::now().to_rfc3339(),
        last_played: Utc::now().to_rfc3339().into(),
        play_time_secs: initial_runtime,
        version: None,
        itch_url,
        patreon_url: None,
        vndb_rating: None,
        vndb_description: None,
        developer: None,
        publishers: None,
        vndb_length: None,
        vndb_relations: None,
        sandboxed: true,
        missing_build: !installed,
        managed_install: true,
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
        tags: vec!["iCloud Sync".into(), "Spark iOS".into()],
    };

    on_progress(100, "Done!");
    Ok(Pulled { game, download })
}

// Cloud providers can change modification times without changing the save.
fn same_contents(files: &GameFiles, left: &Path, right: &Path) -> Result<bool, String> {
    super::same_file_contents(files, left, right)
}

/// Snapshot before overwriting, including explicitly resolved timestamp ties.
/// Repeated replacements within one second must retain every previous copy.
fn copy_preserving_previous(files: &GameFiles, src: &Path, dst: &Path, side: &str) -> Result<(), String> {
    // A link is replaced below. What it leads to is not a save, so it isn't kept either.
    if files.is_file(dst) {
        if same_contents(files, src, dst)? { return Ok(()); }
        let name = dst.file_name().ok_or("Missing save name")?.to_string_lossy();
        let stamp = files.metadata(dst).and_then(|m| m.modified()).ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()).unwrap_or_default();
        let stem = format!("{name}.conflict_{side}_{stamp}");
        let mut snapshot = dst.with_file_name(&stem);
        while !super::copy_new(files, dst, &snapshot).map_err(|e| format!("Cannot back up {name}: {e}"))? {
            snapshot = dst.with_file_name(format!("{stem}_{}", Uuid::new_v4()));
        }
    }
    files.copy(src, dst).map_err(|e| format!("Cannot copy save: {e}"))
}

/// Saves a restore put back, with the exact time it did so. They carry their
/// original dates, which would otherwise make the replaced copy look like the newer one.
pub type Restored = std::collections::HashMap<PathBuf, std::time::SystemTime>;

/// Perform bidirectional sync between local saves directory and Spark iCloud save directory.
pub fn sync_with_spark(files: &GameFiles, local_dir: &Path, remote_dir: &Path) -> Result<SparkSyncResult, String> {
    sync_with_spark_after_restore(files, local_dir, remote_dir, &Restored::new())
}

/// Sync a title's saves with Spark. `dirs` are its save folders, the main one first, and `files`
/// holds them. Each may have a copy of a slot, and the newest one goes to Spark and to the others.
pub fn sync_title(
    files: &GameFiles,
    dirs: &[PathBuf],
    remote_dir: &Path,
    restored: &Restored,
    removed: &Restored,
) -> Result<SparkSyncResult, String> {
    let main = dirs.first().ok_or("No known save folder for this title.")?;
    let mut working = restored.clone();
    let others = dirs.iter().flat_map(|dir| [dir.clone(), dir.join("sync")]);
    let others: Vec<_> = others.filter(|dir| files.is_dir(dir) && !same_dir(files, dir, main)).collect();
    // Without this one, Spark could be sent an old save and the reader told that all is well.
    let to_main = |e| format!("Couldn’t bring the newest saves to {}: {e}", main.display());
    for other in &others {
        sync_dirs(files, main, other, &mut working, Side::Mirror).map_err(to_main)?;
    }
    let mut gone = Restored::new();
    for (path, at) in removed {
        let Some(name) = path.file_name().map(PathBuf::from) else { continue };
        gone.entry(name).and_modify(|known| *known = (*at).max(*known)).or_insert(*at);
    }
    let made = !files.clone().and(remote_dir).is_dir(remote_dir);
    let (mut result, _) = sync_dirs(&files.clone().and(remote_dir), main, remote_dir, &mut working, Side::Spark(&gone))?;
    if made {
        result.message += &format!(" {}", new_folder_note(remote_dir));
    }
    if result.held_back > 0 {
        result.message += &match result.held_back {
            1 => " 1 slot that a restore removed is still in Spark. Use Compare & sync to bring it back.".to_string(),
            n => format!(" {n} slots that a restore removed are still in Spark. Use Compare & sync to bring them back."),
        };
    }
    for other in &others {
        let (_, not_mirrored) = sync_dirs(files, main, other, &mut working, Side::Mirror).map_err(to_main)?;
        if let Some(e) = not_mirrored {
            result.message += &format!(" The saves in {} couldn’t be updated: {e}", other.display());
        }
    }
    Ok(result)
}

/// What to tell the reader when a sync made the folder it used.
pub fn new_folder_note(folder: &Path) -> String {
    let name = folder.file_name().unwrap_or_default().to_string_lossy();
    format!("Made a new folder, “{name}”; to use one you already have, rename the title to match it.")
}

/// `sync_title` for a title with at most one more save folder, inside the game.
pub fn sync_title_with_spark(
    files: &GameFiles,
    local_dir: &Path,
    in_tree_dir: Option<&Path>,
    remote_dir: &Path,
    restored: &Restored,
) -> Result<SparkSyncResult, String> {
    let dirs: Vec<_> = [local_dir].into_iter().chain(in_tree_dir).map(Path::to_path_buf).collect();
    sync_title(files, &dirs, remote_dir, restored, &Restored::new())
}

/// Like `sync_with_spark`, but a restored save counts as changed when it was restored.
pub fn sync_with_spark_after_restore(
    files: &GameFiles,
    local_dir: &Path,
    remote_dir: &Path,
    restored: &Restored,
) -> Result<SparkSyncResult, String> {
    let mut working = restored.clone();
    sync_dirs(files, local_dir, remote_dir, &mut working, Side::Spark(&Restored::new())).map(|(result, _)| result)
}

/// What the second folder of a sync is.
enum Side<'a> {
    /// Another folder of the title itself. It is only a copy, so a save that can't be written there
    /// is returned as the second value instead of stopping the rest.
    Mirror,
    /// Spark's, with the names of the slots a restore removed here, and when.
    Spark(&'a Restored),
}

/// `files` holds both folders.
fn sync_dirs(
    files: &GameFiles,
    local_dir: &Path,
    remote_dir: &Path,
    restored: &mut Restored,
    side: Side,
) -> Result<(SparkSyncResult, Option<String>), String> {
    files.create_dir_all(local_dir).map_err(|e| format!("Failed to create local save dir: {e}"))?;
    files.create_dir_all(remote_dir).map_err(|e| format!("Failed to create Spark iCloud dir: {e}"))?;

    let mut pulled = 0;
    let mut pushed = 0;
    let mut conflicts = 0;
    let mut unchanged = 0;
    let mut unresolved = 0;
    let mut held_back = 0;
    let mut not_mirrored = None;
    let mirror_local = matches!(side, Side::Mirror);
    let removed_at = |name: &str| match side {
        Side::Spark(removed) => removed.get(&Path::new(name).with_extension("save")).copied(),
        Side::Mirror => None,
    };

    let local_files = list_save_files(files, local_dir)?;
    let remote_files = list_save_files(files, remote_dir)?;

    let mut all_names = std::collections::BTreeSet::new();
    for name in local_files.keys() {
        all_names.insert(name.clone());
    }
    for name in remote_files.keys() {
        all_names.insert(name.clone());
    }

    for name in all_names {
        let local_entry = local_files.get(&name);
        let remote_entry = remote_files.get(&name);

        match (local_entry, remote_entry) {
            (Some(_), None) => {
                let src = local_dir.join(&name);
                let dst = remote_dir.join(&name);
                match files.copy(&src, &dst).map_err(|e| format!("Cannot sync {name}: {e}")) {
                    Err(e) if mirror_local => {
                        not_mirrored = Some(e);
                        continue;
                    }
                    copied => copied?,
                }
                if mirror_local {
                    propagate_restored(files, restored, &src, &dst);
                } else {
                    date_restored(files, restored, &src, &dst)?;
                }
                pushed += 1;
            }
            (None, Some(remote_meta)) => {
                let gone = removed_at(&name).and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
                let remote_time = effective_time(remote_meta.mtime, None);
                if gone.is_some_and(|at| compare_times(remote_time, TimeRange::exact(at)).is_le()) {
                    held_back += usize::from(name.ends_with(".save"));
                    continue;
                }
                let src = remote_dir.join(&name);
                let dst = local_dir.join(&name);
                files.copy(&src, &dst).map_err(|e| format!("Cannot sync {name}: {e}"))?;
                if mirror_local {
                    propagate_restored(files, restored, &src, &dst);
                }
                pulled += 1;
            }
            (Some(local_meta), Some(remote_meta)) => {
                let local = local_dir.join(&name);
                let remote = remote_dir.join(&name);
                if same_contents(files, &local, &remote).map_err(|e| format!("Cannot compare {name}: {e}"))? {
                    if mirror_local {
                        merge_restored(files, restored, &local, &remote);
                    } else {
                        date_restored(files, restored, &local, &remote)?;
                    }
                    unchanged += 1;
                    continue;
                }

                conflicts += 1;
                let local_time = effective_time(local_meta.mtime, restored_time(files, restored, &local));
                let remote_time = effective_time(remote_meta.mtime, restored_time(files, restored, &remote));
                let (source, destination, side, counter) = match compare_times(remote_time, local_time) {
                    std::cmp::Ordering::Greater => (&remote, &local, "local", &mut pulled),
                    std::cmp::Ordering::Less => (&local, &remote, "spark", &mut pushed),
                    // There is no reliable winner. Leave both copies for Compare.
                    std::cmp::Ordering::Equal => {
                        unresolved += 1;
                        continue;
                    }
                };
                match copy_preserving_previous(files, source, destination, side) {
                    Err(e) if mirror_local && side == "spark" => {
                        not_mirrored = Some(e);
                        continue;
                    }
                    copied => copied?,
                }
                if mirror_local {
                    propagate_restored(files, restored, source, destination);
                } else {
                    date_restored(files, restored, source, destination)?;
                    restored.remove(&canonical_path(files, destination));
                }
                *counter += 1;
            }
            (None, None) => {}
        }
    }

    let message = if unresolved > 0 {
        let files = if unresolved == 1 { "file" } else { "files" };
        format!("{pulled} downloaded, {pushed} uploaded. Review {unresolved} tied {files} in Compare & sync.")
    } else if pulled + pushed == 0 {
        "No changes to sync.".to_string()
    } else {
        let copies = if conflicts == 1 { "copy" } else { "copies" };
        format!("Sync complete: {pulled} downloaded, {pushed} uploaded, {conflicts} previous {copies} backed up.")
    };
    let result = SparkSyncResult {
        pulled,
        pushed,
        conflicts,
        unresolved,
        unchanged,
        held_back,
        message,
    };
    Ok((result, not_mirrored))
}

fn canonical_path(files: &GameFiles, path: &Path) -> PathBuf {
    files.real(path).unwrap_or_else(|_| path.to_path_buf())
}

fn same_dir(files: &GameFiles, a: &Path, b: &Path) -> bool {
    a == b || matches!((files.real(a), files.real(b)), (Ok(x), Ok(y)) if x == y)
}

/// Date a restored save's copy in Spark by when it was restored. Its own, older date would let
/// another computer put back the save that the restore replaced.
fn date_restored(files: &GameFiles, restored: &Restored, src: &Path, dst: &Path) -> Result<(), String> {
    let Some(at) = restored.get(&canonical_path(files, src)) else { return Ok(()) };
    let date = |e| cannot_date(dst, e);
    if files.metadata(dst).and_then(|m| m.modified()).map_err(date)? < *at {
        files.date(dst, *at).map_err(date)?;
    }
    Ok(())
}

fn cannot_date(path: &Path, e: std::io::Error) -> String {
    format!("Cannot set the date of {}, so another device may put back an older save: {e}", path.display())
}

fn propagate_restored(files: &GameFiles, restored: &mut Restored, src: &Path, dst: &Path) {
    let dst_key = canonical_path(files, dst);
    if let Some(at) = restored.get(&canonical_path(files, src)).copied() {
        restored.insert(dst_key, at);
    } else {
        restored.remove(&dst_key);
    }
}

fn merge_restored(files: &GameFiles, restored: &mut Restored, left: &Path, right: &Path) {
    let left_key = canonical_path(files, left);
    let right_key = canonical_path(files, right);
    let merged = match (
        restored.get(&left_key).copied(),
        restored.get(&right_key).copied(),
    ) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) | (None, Some(a)) => Some(a),
        (None, None) => None,
    };
    if let Some(at) = merged {
        restored.insert(left_key, at);
        restored.insert(right_key, at);
    }
}

/// A timestamp's uncertainty window `[lo, hi)` since `UNIX_EPOCH`.
///
/// Timestamps with sub-second precision (or recorded directly from the clock on restore)
/// are exact points `[t, t + 1ns)`. Whole-second file mtimes may have been truncated down
/// by a 1-second drive (odd second: `[s, s + 1s)`) or a 2-second FAT drive (even second:
/// `[s, s + 2s)`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TimeRange {
    lo: std::time::Duration,
    hi: std::time::Duration,
}

impl TimeRange {
    fn exact(t: std::time::Duration) -> Self {
        Self {
            lo: t,
            hi: t.saturating_add(std::time::Duration::from_nanos(1)),
        }
    }

    fn from_file(t: std::time::Duration) -> Self {
        if t.subsec_nanos() != 0 {
            Self::exact(t)
        } else if t.as_secs() % 2 == 1 {
            Self {
                lo: t,
                hi: t.saturating_add(std::time::Duration::from_secs(1)),
            }
        } else {
            Self {
                lo: t,
                hi: t.saturating_add(std::time::Duration::from_secs(2)),
            }
        }
    }
}

fn effective_time(
    file_mtime: std::time::Duration,
    restored_at: Option<std::time::Duration>,
) -> TimeRange {
    match restored_at {
        Some(r) if r >= file_mtime => TimeRange::exact(r),
        _ => TimeRange::from_file(file_mtime),
    }
}

/// Compare two timestamps conservatively: overlapping uncertainty windows tie (`Equal`)
/// so sync keeps both files in a conflict rather than overwriting when order is unclear.
fn compare_times(a: TimeRange, b: TimeRange) -> std::cmp::Ordering {
    if a.hi <= b.lo {
        std::cmp::Ordering::Less
    } else if b.hi <= a.lo {
        std::cmp::Ordering::Greater
    } else {
        std::cmp::Ordering::Equal
    }
}

fn parse_rfc3339_duration(ts: &str) -> std::time::Duration {
    chrono::DateTime::parse_from_rfc3339(ts)
        .ok()
        .and_then(|d| {
            let secs = u64::try_from(d.timestamp()).ok()?;
            Some(std::time::Duration::new(secs, d.timestamp_subsec_nanos()))
        })
        .unwrap_or(std::time::Duration::ZERO)
}

/// When a restore put this file back, if recorded.
fn restored_time(files: &GameFiles, restored: &Restored, path: &Path) -> Option<std::time::Duration> {
    if restored.is_empty() {
        return None;
    }
    restored
        .get(&canonical_path(files, path))
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
}

#[derive(Clone, Copy)]
struct FileMeta {
    mtime: std::time::Duration,
}

fn list_save_files(files: &GameFiles, dir: &Path) -> Result<std::collections::HashMap<String, FileMeta>, String> {
    // Device-specific progress is not portable across signing contexts.
    let is_save = |name: &str| {
        let lower = name.to_ascii_lowercase();
        !lower.contains(".conflict_") && (lower.ends_with(".save") || lower.ends_with(".png"))
    };
    let items = files.list(dir).map_err(|e| e.to_string())?;
    Ok(items
        .iter()
        .filter(|item| item.is_file() && is_save(&item.name()))
        .filter_map(|item| {
            let mtime = item.metadata().ok()?.modified().ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .unwrap_or_default();
            Some((item.name(), FileMeta { mtime }))
        })
        .collect())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SparkSlotDiff {
    pub slot_key: String,
    pub display_name: String,
    pub local_slot: Option<crate::saves::SaveSlot>,
    pub remote_slot: Option<crate::saves::SaveSlot>,
    pub status: String, // "in_sync" | "local_newer" | "spark_newer" | "local_only" | "spark_only"
    pub delta_seconds: i64,
    pub delta_description: String,
}

/// Normalize slot filenames to canonical keys (e.g. "1-1-LT1.save" -> "1-1", "auto-1.save" -> "auto-1")
pub fn normalize_slot_key(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower == "persistent" || lower.starts_with("persistent.") {
        return "persistent".to_string();
    }
    let mut stem = name;
    if let Some(i) = stem.rfind('.') {
        stem = &stem[..i];
    }
    for suffix in ["-LT1", "_LT1", "-LT1save", "_LT1save"] {
        if let Some(stripped) = stem.strip_suffix(suffix) {
            stem = stripped;
            break;
        }
        let stem_lower = stem.to_ascii_lowercase();
        let suf_lower = suffix.to_ascii_lowercase();
        if stem_lower.ends_with(&suf_lower) {
            stem = &stem[..stem.len() - suffix.len()];
            break;
        }
    }
    stem.to_string()
}

pub fn human_slot_label(key: &str) -> String {
    if key == "persistent" {
        "Persistent Data".to_string()
    } else if let Some(rest) = key.strip_prefix("auto-") {
        format!("Auto {rest}")
    } else if let Some(rest) = key.strip_prefix("quick-") {
        format!("Quick {rest}")
    } else {
        format!("Slot {key}")
    }
}

pub fn describe_delta(delta_secs: i64) -> String {
    let abs_secs = delta_secs.abs();
    let is_local = delta_secs > 0;
    let subject = if is_local { "Local" } else { "Spark" };

    if abs_secs == 0 {
        return "Same time".to_string();
    }

    let time_str = if abs_secs < 60 {
        "a few seconds".to_string()
    } else if abs_secs < 3600 {
        let mins = abs_secs / 60;
        format!("{mins}m")
    } else if abs_secs < 86400 {
        let hrs = abs_secs / 3600;
        let mins = (abs_secs % 3600) / 60;
        if mins > 0 {
            format!("{hrs}h {mins}m")
        } else {
            format!("{hrs}h")
        }
    } else {
        let days = abs_secs / 86400;
        let hrs = (abs_secs % 86400) / 3600;
        if hrs > 0 {
            format!("{days}d {hrs}h")
        } else {
            format!("{days}d")
        }
    };

    format!("{subject} is {time_str} ahead")
}

pub(crate) fn is_live_slot_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    !lower.contains(".conflict_")
        && !lower.ends_with("-lt1save")
        && !lower.ends_with("_lt1save")
        && !lower.ends_with(".png")
        && (lower.ends_with(".save") || lower == "persistent" || lower.starts_with("persistent."))
}

/// Scan save files in the Spark iCloud directory and wrap them into SaveSlots.
pub fn scan_spark_remote_slots(
    remote_dir: &Path,
    game_id: &str,
    app_data: Option<&Path>,
) -> Vec<crate::saves::SaveSlot> {
    let mut slots = Vec::new();
    let files = GameFiles::default().and(remote_dir);
    let thumbs_dir = app_data.map(|ad| ad.join("covers").join("spark_thumbs"));
    let own = thumbs_dir.iter().fold(GameFiles::default(), |own, dir| own.and(dir));
    if let Some(ref td) = thumbs_dir {
        let _ = own.create_dir_all(td);
    }

    for item in files.items(remote_dir).into_iter().filter(|item| item.is_file()) {
        let path = item.path();
        let fname = item.name();
        let lower = fname.to_ascii_lowercase();
        if !is_live_slot_name(&lower) {
            continue;
        }
        let is_persistent = lower == "persistent" || lower.starts_with("persistent.");

        let metadata = match item.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };

        let mtime = metadata.modified().unwrap_or(std::time::UNIX_EPOCH);
        let ts = crate::saves::mtime_to_rfc3339(mtime);

        let norm_key = normalize_slot_key(&fname);
        let display_name = Some(human_slot_label(&norm_key));
        let kind = if lower.starts_with("auto") {
            "auto".to_string()
        } else if lower.starts_with("quick") {
            "quick".to_string()
        } else if is_persistent {
            "persistent".to_string()
        } else {
            "manual".to_string()
        };

        let mut screenshot = None;
        let mut slot_play_time_secs = None;
        if lower.ends_with(".save") {
            if let Some(ref td) = thumbs_dir {
                let thumb_file = td.join(format!("{game_id}_{norm_key}.png"));
                if own.is_file(&thumb_file) {
                    screenshot = Some(thumb_file.to_string_lossy().into_owned());
                } else if let Some(bytes) = extract_screenshot_from_save(&files, &path) {
                    if own.write(&thumb_file, &bytes).is_ok() {
                        screenshot = Some(thumb_file.to_string_lossy().into_owned());
                    }
                }
            }
            if let Some(info) = extract_playtime_from_save(&files, &path) {
                slot_play_time_secs = Some(info.runtime_secs);
            }
        }

        slots.push(crate::saves::SaveSlot {
            id: format!("spark:{}", path.display()),
            game_id: game_id.to_string(),
            slot_name: fname,
            file_path: path.to_string_lossy().into_owned(),
            screenshot,
            timestamp: ts,
            is_backup: false,
            display_name,
            kind,
            size_bytes: metadata.len(),
            play_time_secs: slot_play_time_secs,
            load_slot_id: Some(norm_key),
            save_dir: Some(remote_dir.to_string_lossy().into_owned()),
            page_name: None,
        });
    }

    slots.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    slots
}

/// Produce paired diffs between local slots and remote Spark slots.
pub fn diff_save_slots(
    files: &GameFiles,
    local_slots: &[crate::saves::SaveSlot],
    remote_dir: &Path,
    game_id: &str,
    app_data: Option<&Path>,
    restored: &Restored,
) -> Vec<SparkSlotDiff> {
    let files = &files.clone().and(remote_dir);
    let remote_slots = scan_spark_remote_slots(remote_dir, game_id, app_data);

    let mut local_map = std::collections::BTreeMap::new();
    for slot in local_slots.iter().filter(|s| !s.is_backup && !s.slot_name.contains(".conflict_")) {
        let key = normalize_slot_key(&slot.slot_name);
        local_map.insert(key, slot.clone());
    }

    let mut remote_map = std::collections::BTreeMap::new();
    for slot in remote_slots {
        let key = normalize_slot_key(&slot.slot_name);
        remote_map.insert(key, slot);
    }

    let mut all_keys: std::collections::BTreeSet<String> = local_map.keys().cloned().collect();
    for rk in remote_map.keys() {
        all_keys.insert(rk.clone());
    }

    let mut diffs = Vec::new();

    for key in all_keys {
        let loc = local_map.get(&key).cloned();
        let rem = remote_map.get(&key).cloned();

        let display_name = loc
            .as_ref()
            .and_then(|s| s.display_name.clone())
            .or_else(|| rem.as_ref().and_then(|s| s.display_name.clone()))
            .unwrap_or_else(|| human_slot_label(&key));

        match (loc, rem) {
            (Some(local), Some(remote)) => {
                let local_time = effective_time(
                    parse_rfc3339_duration(&local.timestamp),
                    restored_time(files, restored, Path::new(&local.file_path)),
                );
                let remote_time = effective_time(
                    parse_rfc3339_duration(&remote.timestamp),
                    restored_time(files, restored, Path::new(&remote.file_path)),
                );
                let raw_delta = local_time.lo.as_secs() as i64 - remote_time.lo.as_secs() as i64;

                let (status, delta_secs, delta_description) = match same_contents(
                    files, Path::new(&local.file_path), Path::new(&remote.file_path),
                ) {
                    Ok(true) => ("in_sync".to_string(), 0, "In sync".to_string()),
                    Err(_) => ("unreadable".to_string(), 0, "Could not read both saves".to_string()),
                    Ok(false) => match compare_times(local_time, remote_time) {
                        std::cmp::Ordering::Equal => {
                            ("conflict".to_string(), 0, "Different saves · same time".to_string())
                        }
                        std::cmp::Ordering::Greater => {
                            let d = raw_delta.max(1);
                            ("local_newer".to_string(), d, describe_delta(d))
                        }
                        std::cmp::Ordering::Less => {
                            let d = raw_delta.min(-1);
                            ("spark_newer".to_string(), d, describe_delta(d))
                        }
                    },
                };

                diffs.push(SparkSlotDiff {
                    slot_key: key,
                    display_name,
                    local_slot: Some(local),
                    remote_slot: Some(remote),
                    status,
                    delta_seconds: delta_secs,
                    delta_description,
                });
            }
            (Some(local), None) => {
                diffs.push(SparkSlotDiff {
                    slot_key: key,
                    display_name,
                    local_slot: Some(local),
                    remote_slot: None,
                    status: "local_only".to_string(),
                    delta_seconds: 0,
                    delta_description: "Only on this device".to_string(),
                });
            }
            (None, Some(remote)) => {
                diffs.push(SparkSlotDiff {
                    slot_key: key,
                    display_name,
                    local_slot: None,
                    remote_slot: Some(remote),
                    status: "spark_only".to_string(),
                    delta_seconds: 0,
                    delta_description: "Only in the sync folder".to_string(),
                });
            }
            (None, None) => {}
        }
    }

    // Sort: conflicts/divergent slots first (spark_newer or local_newer), then spark_only/local_only, then in_sync
    diffs.sort_by(|a, b| {
        fn rank(s: &str) -> i32 {
            match s {
                "conflict" | "unreadable" | "spark_newer" => 0,
                "local_newer" => 1,
                "spark_only" => 2,
                "local_only" => 3,
                _ => 4,
            }
        }
        rank(&a.status).cmp(&rank(&b.status)).then_with(|| a.slot_key.cmp(&b.slot_key))
    });

    diffs
}

/// Return the first directory in `dirs` that contains a non-conflict file matching `slot_key_or_name`.
pub fn find_slot_dir(files: &GameFiles, dirs: &[PathBuf], slot_key_or_name: &str) -> Option<PathBuf> {
    let holds_it = |dir: &&PathBuf| files.items(dir).iter().any(|item| item.is_file() && is_slot(&item.name(), slot_key_or_name));
    dirs.iter().find(holds_it).cloned()
}

fn is_slot(file_name: &str, slot_key_or_name: &str) -> bool {
    !file_name.contains(".conflict_")
        && (normalize_slot_key(file_name) == normalize_slot_key(slot_key_or_name)
            || file_name.eq_ignore_ascii_case(slot_key_or_name))
}

/// Use one version of a slot, the sync folder's (`pull_spark`) or this computer's (`push_local`),
/// on both sides. `dirs` are the title's save folders, its main one first, and `files` holds all.
///
/// Returns what was chosen for this computer. It keeps its own date, for Continue, so the caller
/// has to note that it was chosen now.
pub fn choose_version(
    files: &GameFiles,
    dirs: &[PathBuf],
    remote_dir: &Path,
    slot: &str,
    action: &str,
) -> Result<(String, Restored), String> {
    let main = dirs.first().ok_or("No known save folder for this title.")?;
    files.create_dir_all(main).map_err(|e| format!("Failed to create local dir: {e}"))?;
    files.create_dir_all(remote_dir).map_err(|e| format!("Failed to create Spark dir: {e}"))?;
    let now = std::time::SystemTime::now();
    let mut chosen = Restored::new();
    let (copied, done) = match action {
        "push_local" => {
            let from = find_slot_dir(files, dirs, slot).unwrap_or_else(|| main.clone());
            (copy_slot(files, &from, remote_dir, slot, "spark")?.iter().filter(|(_, copied)| *copied).count(), "Pushed local save to Spark iOS")
        }
        "pull_spark" => {
            let pulled = copy_slot(files, remote_dir, main, slot, "local")?;
            // Ren'Py opens the newest copy it finds, so one with the replaced save has to go too.
            let others = dirs.iter().flat_map(|dir| [dir.clone(), dir.join("sync")]).filter(|dir| dir != main);
            for dir in others.filter(|dir| find_slot_dir(files, std::slice::from_ref(dir), slot).is_some()) {
                for (path, _) in copy_slot(files, main, &dir, slot, "local")? {
                    chosen.insert(path, now);
                }
            }
            let copied = pulled.iter().filter(|(_, copied)| *copied).count();
            chosen.extend(pulled.into_iter().map(|(path, _)| (path, now)));
            (copied, "Applied save from Spark iOS")
        }
        _ => return Err(format!("Unknown action: {action}")),
    };
    // Another computer goes by the date. With the save's own, it would put back what it still has.
    for item in files.list(remote_dir).map_err(|e| e.to_string())? {
        if item.is_file() && is_slot(&item.name(), slot) {
            files.date(&item.path(), now).map_err(|e| cannot_date(&item.path(), e))?;
        }
    }
    Ok((format!("{done} ({copied} file(s) updated)."), chosen))
}

/// The titles in the library, unless another one would sync `game`'s folder too.
fn titles_beside(game: &Game, library: &[Game]) -> Result<Vec<String>, String> {
    check_own_folder(game, library)?;
    Ok(library.iter().map(|game| game.title.clone()).collect())
}

/// Saves the reader restored, which sync must treat as their latest choice.
fn restored_saves(game: &Game, app_data: &Path) -> Result<Restored, String> {
    if game.engine == "renpy" { super::history::restored(game, app_data) } else { Ok(Restored::new()) }
}

/// Everything **Sync all** does to a title's saves. Says which folder it synced with.
/// The caller holds the title.
pub fn sync_library_title(
    game: &Game,
    library: &[Game],
    app_data: &Path,
    custom_path: Option<String>,
) -> Result<(SparkSyncResult, PathBuf), String> {
    let titles = titles_beside(game, library)?;
    if game.engine != "renpy" {
        return Err("Only the saves of Ren’Py titles can be synced.".into());
    }
    super::history::require_closed(game)?;
    super::check_save_folders(game, app_data)?;
    super::history::protect(game, app_data, "Before sync")?;
    let restored = restored_saves(game, app_data)?;
    let removed = super::history::removed(game, app_data)?;
    let places = super::places(game, app_data);
    let spark_root = sync_root(custom_path)?
        .ok_or("Could not locate iCloud Drive Spark folder. Please specify a folder in Settings.")?;
    let remote_dir = resolve_spark_game_saves_dir(&spark_root, &game.title, &titles);
    let result = sync_title(&places.files, &places.dirs, &remote_dir, &restored, &removed)?;
    Ok((result, remote_dir))
}

/// What **Compare & sync** shows for a title. Changes none of its saves.
pub fn compare_library_title(
    game: &Game,
    library: &[Game],
    app_data: &Path,
    custom_path: Option<String>,
) -> Result<Vec<SparkSlotDiff>, String> {
    let titles = titles_beside(game, library)?;
    let core = crate::cores::get_by_str(&game.engine);
    let ctx = crate::cores::SaveCtx::of(game, app_data);
    let local_slots = core.list_slots(&ctx);
    let files = ctx.files_with(&core.save_dirs(&ctx));
    let restored = restored_saves(game, app_data)?;
    let remote_dir = sync_root(custom_path)?
        .map(|root| resolve_spark_game_saves_dir(&root, &game.title, &titles))
        .unwrap_or_default();
    Ok(diff_save_slots(&files, &local_slots, &remote_dir, &game.id, Some(app_data), &restored))
}

/// What the reader chose for one slot in **Compare & sync**. The caller holds the title.
#[cfg(any(target_os = "macos", test))]
pub fn resolve_library_slot(
    game: &Game,
    library: &[Game],
    app_data: &Path,
    custom_path: Option<String>,
    slot: &str,
    action: &str,
) -> Result<String, String> {
    let titles = titles_beside(game, library)?;
    super::history::require_closed(game)?;
    super::check_save_folders(game, app_data)?;
    super::history::protect(game, app_data, "Before sync")?;
    let places = super::places(game, app_data);
    let spark_root = sync_root(custom_path)?.ok_or("Could not locate iCloud Drive Spark folder")?;
    let remote_dir = resolve_spark_game_saves_dir(&spark_root, &game.title, &titles);
    if action == "keep_both" {
        return super::history::keep_both(game, app_data, &remote_dir, slot);
    }
    let made = !GameFiles::default().and(&spark_root).is_dir(&remote_dir);
    if slot == "persistent" {
        return Err("Gallery and endings stay on their original device.".into());
    }
    let (done, chosen) = choose_version(&places.files.clone().and(&remote_dir), &places.dirs, &remote_dir, slot, action)?;
    if game.engine == "renpy" {
        super::history::note_restored(game, app_data, &chosen)?;
    }
    Ok(if made { format!("{done} {}", new_folder_note(&remote_dir)) } else { done })
}

/// Copy a slot's files between two folders, and say which ones are there now and whether each had
/// to be copied. What they replace is kept beside them.
fn copy_slot(files: &GameFiles, from: &Path, to: &Path, slot: &str, side: &str) -> Result<Vec<(PathBuf, bool)>, String> {
    let mut there = Vec::new();
    for item in files.list(from).map_err(|e| format!("Failed to read source dir: {e}"))? {
        let (path, name) = (item.path(), item.name());
        if !item.is_file() || !is_slot(&name, slot) {
            continue;
        }
        let copy = to.join(&name);
        let differs = !files.exists(&copy)
            || !same_contents(files, &path, &copy).map_err(|e| format!("Cannot compare {name}: {e}"))?;
        if differs {
            copy_preserving_previous(files, &path, &copy, side)?;
        }
        there.push((copy, differs));
    }
    if there.is_empty() {
        return Err(format!("Slot file '{slot}' not found in source directory"));
    }
    Ok(there)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// Both folders of a test, as a title's own.
    fn both(a: &Path, b: &Path) -> GameFiles {
        GameFiles::default().and(a).and(b)
    }

    #[test]
    fn what_vncove_adds_to_a_title_with_only_saves_is_no_game() {
        use crate::cores::{renpy, FontCtx};
        let temp = tempfile::tempdir().unwrap();
        let title = temp.path().join("Title");
        let game = title.join("game");
        fs::create_dir_all(game.join("saves")).unwrap();
        let font = temp.path().join("Paper.ttf");
        fs::write(&font, "font").unwrap();

        renpy::fonts::apply(&FontCtx { game_path: &title, project_root: &title, font_paths: &[font], app_data: temp.path() }).unwrap();
        assert!(game.join("Paper.ttf").exists());
        renpy::fonts::apply_dyslexic(&title).unwrap();
        renpy::translate::write::apply(&title, "ja", &[("Hello".into(), "こんにちは".into())]).unwrap();
        let tweaks = renpy::tweaks::RenpyTweaks { skip_unseen: true, ..Default::default() };
        renpy::tweaks::apply_tweaks(&title, &tweaks).unwrap();
        let scripts = fs::read_dir(&game).unwrap().filter(|file| file.as_ref().unwrap().path().extension().is_some_and(|e| e == "rpy"));
        assert_eq!(scripts.count(), 3);
        assert!(!is_game_installed(&title));

        fs::write(game.join("archive.rpa"), "story").unwrap();
        assert!(is_game_installed(&title));
    }

    #[test]
    fn download_names_from_a_page_never_carry_folders() {
        for (given, want) in [
            ("Game-1.0-mac.zip", "Game-1.0-mac.zip"),
            ("../../../Library/LaunchAgents/evil.zip", "evil.zip"),
            ("/etc/evil.zip", "evil.zip"),
            ("..\\..\\evil.zip", "evil.zip"),
            ("C:evil.zip", "Cevil.zip"),
            ("..", "game_build.zip"),
            ("a/", "game_build.zip"),
            ("", "game_build.zip"),
        ] {
            assert_eq!(download_file_name(given), want, "{given}");
        }
    }

    #[test]
    fn prefix_never_splits_a_character() {
        assert_eq!(prefix("aé", 2), "a");
        assert_eq!(prefix("aé", 3), "aé");
        assert_eq!(prefix("ab", 300), "ab");
    }

    #[tokio::test]
    async fn builds_download_only_from_itch_pages_over_https() {
        assert!(resolve_itch_direct_download("https://evil.example/?itch.io").await.is_err());
        let dir = tempfile::tempdir().unwrap();
        for url in ["http://example.com/game.zip", "https://127.0.0.1/game.zip"] {
            let result = download_and_extract_game(url, "g.zip", dir.path(), dir.path(), &Cancel::new(None), |_, _| {}).await;
            assert!(result.is_err(), "{url}");
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn stopping_the_download_copies_and_adds_nothing() {
        let temp = tempfile::tempdir().unwrap();
        let (root, library) = (temp.path().join("Spark"), temp.path().join("library"));
        std::fs::create_dir_all(root.join("PaperBoat")).unwrap();
        std::fs::write(root.join("PaperBoat/1-1-LT1.save"), "save").unwrap();
        let mut linked = library_game(&root, temp.path(), "Paper Boat").await;
        linked.itch_url = Some("https://studio.itch.io/paper-boat".into());
        downloads::cancel("stopped".into());
        let cancel = Cancel::new(Some("stopped".into()));
        let pulled = pull_icloud_game_with_options(&root, "PaperBoat", &library, temp.path(), Some(&cancel), Some(&linked), |_, _| {}).await;
        assert_eq!(pulled.err().as_deref(), Some(downloads::CANCELLED));
        assert!(library.join("Template").exists() && !library.join("Paper Boat").exists());
    }

    #[test]
    fn only_a_download_can_be_stopped_and_not_the_unpacking() {
        let can_cancel = |percent| ICloudDownloadProgress::new("PaperBoat", "Paper Boat".into(), percent, "").can_cancel;
        assert!([2, 5, 40, 85].into_iter().all(can_cancel));
        assert!(![UNPACKING, 90, 96, 97, 100].into_iter().any(can_cancel));
    }

    #[test]
    fn the_folder_around_sparks_saves_leads_to_them() {
        let temp = tempfile::tempdir().unwrap();
        let folder = |name: &str, save: Option<&str>| {
            let folder = temp.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            if let Some(save) = save {
                std::fs::create_dir_all(folder.join(save).parent().unwrap()).unwrap();
                std::fs::write(folder.join(save), "save").unwrap();
            }
            folder
        };
        let found = |root: &Path| sync_root(Some(root.to_string_lossy().into_owned())).unwrap().unwrap();
        let top = folder("Top", Some("Saves/PaperBoat/1-1-LT1.save"));
        assert_eq!(found(&top), top.join("Saves"));
        assert_eq!(found(&top.join("Saves")), top.join("Saves"));
        let container = folder("Container", Some("Documents/Saves/PaperBoat/saves/1-1-LT1.save"));
        assert_eq!(found(&container), container.join("Documents/Saves"));
        // These are folders of titles, and one is called Saves.
        for (name, save) in [("Plain", "PaperBoat/1-1-LT1.save"), ("One", "Saves/1-1-LT1.save"), ("Other", "Saves/saves/1-1-LT1.save")] {
            let titles = folder(name, Some(save));
            assert_eq!(found(&titles), titles, "{name}");
        }
        assert!(sync_root(Some(temp.path().join("Gone").to_string_lossy().into_owned())).is_err());
    }

    #[test]
    fn a_chosen_folder_that_has_titles_is_never_left_for_the_one_inside() {
        let folder = |files: &[&str]| {
            let temp = tempfile::tempdir().unwrap();
            for file in files {
                let path = temp.path().join(file);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "save").unwrap();
            }
            std::fs::create_dir_all(temp.path().join("Saves")).unwrap();
            let found = chosen_folder(temp.path().to_string_lossy().into_owned()).unwrap();
            (temp, found)
        };
        for save in ["Paper Boat/saves/1-1-LT1.save", "Paper Boat/persistent", "Paper Boat/saves/.1-1-LT1.save.icloud"] {
            // An empty `Saves` has nothing to tell the reader about.
            let (top, found) = folder(&[save]);
            assert_eq!(found, SyncFolder { path: top.path().into(), is_inner: false, unseen: None }, "{save}");
            let (top, found) = folder(&[save, "Saves/Lantern/1-1-LT1.save"]);
            assert_eq!(found, SyncFolder { path: top.path().into(), is_inner: false, unseen: Some(top.path().join("Saves")) }, "{save}");
        }
        for files in [&[][..], &["Paper Boat/notes.txt"], &["Saves/Lantern/1-1-LT1.save"]] {
            let (top, found) = folder(files);
            assert_eq!(found, SyncFolder { path: top.path().join("Saves"), is_inner: true, unseen: None }, "{files:?}");
        }
    }

    #[test]
    fn signs_tell_titles_apart_and_spaces_in_a_folder_name_do_not() {
        for (a, b) in [("Tides", "tides "), ("SongOfTheTides", "Song of the Tides"), ("A_ B", "A: B")] {
            assert!(same_title(a, b) && same_title(b, a), "{a}, {b}");
        }
        for (a, b) in [("Tides+", "Tides"), ("Tides!", "Tides?"), ("Tides 2", "Tides"), ("", "")] {
            assert!(!same_title(a, b) && !same_title(b, a), "{a}, {b}");
        }
    }

    #[test]
    fn folder_names_become_titles() {
        for (folder, title) in [
            ("TheLanternKeeper", "The Lantern Keeper"),
            ("SongOfTheTides", "Song of the Tides"),
            ("AStormInSpring", "A Storm in Spring"),
            ("WhereTheRoadEndsAt", "Where the Road Ends At"),
            ("ABCLanterns", "ABC Lanterns"),
            ("MP3Diaries", "MP3 Diaries"),
            ("3DGarden", "3D Garden"),
            ("Room13Stories", "Room 13 Stories"),
            ("The2ndLighthouse", "The 2nd Lighthouse"),
            ("MoonlightVN", "Moonlight VN"),
            ("Paper_Moon_VN", "Paper_Moon_VN"),
            ("LanternFestival_v2", "LanternFestival_v2"),
            ("LanternFestival_v1.2", "LanternFestival_v1.2"),
            ("Lev2", "Lev 2"),
            ("Already Spaced Name", "Already Spaced Name"),
            ("VN", "VN"),
        ] {
            assert_eq!(folder_to_title(folder), title, "{folder}");
        }
    }

    #[test]
    fn folders_match_titles_however_they_are_spaced() {
        let temp = tempfile::tempdir().unwrap();
        for folder in ["TheLanternKeeper", "SongOfTheTidesVN", "ABCLanterns", "Room13Stories", "Chapter1.1", "Lantern"] {
            fs::create_dir_all(temp.path().join(folder).join("saves")).unwrap();
        }
        for (title, folder) in [
            ("The Lantern Keeper", "TheLanternKeeper"),
            ("the lantern keeper", "TheLanternKeeper"),
            ("Song of the Tides VN", "SongOfTheTidesVN"),
            ("Song Of The Tides VN", "SongOfTheTidesVN"),
            ("ABC Lanterns", "ABCLanterns"),
            // How an earlier version spaced the same folder.
            ("A B C Lanterns", "ABCLanterns"),
            ("Room 13 Stories", "Room13Stories"),
            ("Lantern", "Lantern"),
        ] {
            assert_eq!(resolve_spark_game_saves_dir(temp.path(), title, &[]), temp.path().join(folder).join("saves"), "{title}");
        }
        for title in ["Room 1.3 Stories", "Chapter 11", "Lantern Keeper", "Song of the Tides"] {
            assert_eq!(resolve_spark_game_saves_dir(temp.path(), title, &[]), temp.path().join(title), "{title}");
        }
    }

    #[test]
    fn a_folder_that_only_looks_like_a_title_is_not_its_folder() {
        for (title, folder) in [
            ("Moonlight", "MoonlightVN"),
            ("Lantern!!", "Lantern!"),
            ("Teapot+", "Teapot"),
            ("Lantern \u{221E}", "Lantern \u{2206}"),
            ("The Lantern-Keeper", "TheLanternKeeper"),
            ("Rewind", "Re_Wind"),
            ("Re Wind", "Re_Wind"),
            ("DayNight", "Day Night"),
            ("Paper Moon", "Paper_Moon"),
            // `が` with a separate accent mark is not `か`.
            ("か", "か\u{3099}"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            fs::create_dir_all(temp.path().join(folder).join("saves")).unwrap();
            assert_eq!(resolve_spark_game_saves_dir(temp.path(), title, &[]), temp.path().join(title), "{title} / {folder}");
        }
    }

    #[tokio::test]
    async fn a_folder_goes_to_the_one_title_it_names_most_directly() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Spark");
        let folders = ["MoonlightVN", "PaperBoat", "Paper_Kite"];
        for folder in folders {
            fs::create_dir_all(root.join(folder).join("saves")).unwrap();
            fs::write(root.join(folder).join("saves").join("1-1-LT1.save"), b"save").unwrap();
        }
        let template = pull_icloud_game_with_options(&root, "PaperBoat", &temp.path().join("library"), &temp.path().join("app"), None, None, |_, _| {})
            .await
            .unwrap()
            .game;
        let games: Vec<Game> = ["Moonlight", "Moonlight VN", "Paperboat", "Paper Boat", "Paper  Kite", "PaperKite"]
            .iter()
            .map(|title| Game { id: (*title).into(), title: (*title).into(), ..template.clone() })
            .collect();
        let titles: Vec<String> = games.iter().map(|game| game.title.clone()).collect();

        // `Paper_Kite` is as near to one spelling as the other, so neither gets it.
        for (folder, owner) in [("MoonlightVN", Some("Moonlight VN")), ("PaperBoat", Some("Paperboat")), ("Paper_Kite", None)] {
            assert_eq!(find_library_match(&games, &root, folder).map(|g| g.title.as_str()), owner, "{folder}");
            for title in &titles {
                let used = resolve_spark_game_saves_dir(&root, title, &titles) == root.join(folder).join("saves");
                assert_eq!(used, owner == Some(title.as_str()), "{title} / {folder}");
            }
        }
    }

    fn contents(dir: &Path) -> std::collections::BTreeMap<String, String> {
        fs::read_dir(dir)
            .map(|items| {
                items
                    .map(|item| item.unwrap())
                    .map(|item| (item.file_name().into_string().unwrap(), fs::read_to_string(item.path()).unwrap()))
                    .collect()
            })
            .unwrap_or_default()
    }

    async fn library_game(root: &Path, temp: &Path, title: &str) -> Game {
        fs::create_dir_all(root.join("Template")).unwrap();
        let template = pull_icloud_game_with_options(root, "Template", &temp.join("library"), &temp.join("app"), None, None, |_, _| {})
            .await
            .unwrap()
            .game;
        fs::remove_dir(root.join("Template")).unwrap();
        Game { id: title.into(), title: title.into(), ..template }
    }

    // VNCove writes `/`, `\` and `:` as `_` when it makes a folder.
    #[tokio::test]
    async fn games_that_differ_only_by_what_a_folder_name_cannot_hold_never_share_saves() {
        let restored = Restored::new();
        for pair in [["Re:Wind", "Rewind"], ["Day/Night", "Day Night"], ["Lantern: Dusk", "Lantern Dusk"]] {
            for [first, second] in [pair, [pair[1], pair[0]]] {
                // Whether the first game is still in the library when the second one syncs.
                for first_listed in [true, false] {
                    let case = format!("{first} then {second}, listed: {first_listed}");
                    let temp = tempfile::tempdir().unwrap();
                    let root = temp.path().join("Spark");
                    let [one, two] = [("one", first, "2-1-LT1.save"), ("two", second, "3-1-LT1.save")].map(|(name, title, slot)| {
                        let local = temp.path().join(name);
                        fs::create_dir_all(&local).unwrap();
                        for slot in ["1-1-LT1.save", slot] {
                            fs::write(local.join(slot), title).unwrap();
                        }
                        local
                    });
                    let sync = |local: &Path, title: &str, library: &[&str]| {
                        let library: Vec<String> = library.iter().map(|t| t.to_string()).collect();
                        let remote = resolve_spark_game_saves_dir(&root, title, &library);
                        sync_title_with_spark(&both(local, &root), local, None, &remote, &restored).unwrap();
                        remote
                    };

                    let first_remote = sync(&one, first, &[first]);
                    let before = (contents(&one), contents(&first_remote));
                    let library: &[&str] = if first_listed { &[first, second] } else { &[second] };
                    let second_remote = sync(&two, second, library);

                    assert_ne!(first_remote, second_remote, "{case}");
                    assert_eq!((contents(&one), contents(&first_remote)), before, "{case}");
                    assert_eq!(contents(&two), contents(&second_remote), "{case}");
                    assert!(contents(&two).values().all(|save| save == second), "{case}");

                    // Bulk sync: every title finds its folder, then each one syncs.
                    let before = [contents(&one), contents(&two), contents(&first_remote), contents(&second_remote)];
                    assert_eq!(sync(&one, first, &[first, second]), first_remote, "{case}");
                    assert_eq!(sync(&two, second, &[first, second]), second_remote, "{case}");
                    assert_eq!([contents(&one), contents(&two), contents(&first_remote), contents(&second_remote)], before, "{case}");

                    // The pull window links each folder to its own title, and to no other.
                    let games = [library_game(&root, temp.path(), first).await, library_game(&root, temp.path(), second).await];
                    let linked = |games: &[Game], folder: &Path| {
                        let folder = folder.file_name().unwrap().to_str().unwrap().to_string();
                        let candidate = scan_icloud_candidates(games, &root).into_iter().find(|c| c.folder_name == folder).unwrap();
                        (candidate.local_game_id, candidate.title, folder)
                    };
                    assert_eq!(linked(&games, &first_remote).0.as_deref(), Some(first), "{case}");
                    assert_eq!(linked(&games, &second_remote).0.as_deref(), Some(second), "{case}");

                    // Without its owner, a folder pulls as a title of its own that leads back to it.
                    for (other, remote) in [(&games[1], &first_remote), (&games[0], &second_remote)] {
                        let (id, title, folder) = linked(std::slice::from_ref(other), remote);
                        assert_eq!(id, None, "{case}");
                        assert_ne!(title.to_lowercase(), other.title.to_lowercase(), "{case}");
                        let pulled = pull_icloud_game_with_options(&root, &folder, &temp.path().join("library"), &temp.path().join("app"), None, None, |_, _| {})
                            .await
                            .unwrap()
            .game;
                        assert_eq!(pulled.title, title, "{case}");
                        assert_eq!(resolve_spark_game_saves_dir(&root, &title, &[]), *remote, "{case}");
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn the_pull_window_lists_every_folder_that_holds_saves() {
        for (folders, with_saves, listed) in [
            (["PaperMoon", "Paper_Moon"], vec!["PaperMoon", "Paper_Moon"], vec!["Paper Moon", "Paper_Moon"]),
            (["PaperMoon", "Paper_Moon"], vec!["Paper_Moon"], vec!["Paper_Moon"]),
            (["PaperMoon", "Paper Moon"], vec!["PaperMoon", "Paper Moon"], vec!["Paper Moon", "PaperMoon"]),
            (["PaperMoon", "Paper Moon"], vec!["PaperMoon"], vec!["PaperMoon"]),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let root = temp.path().join("Spark");
            for folder in folders {
                fs::create_dir_all(root.join(folder)).unwrap();
            }
            for folder in &with_saves {
                fs::write(root.join(folder).join("1-1-LT1.save"), folder).unwrap();
            }
            let candidates = scan_icloud_candidates(&[], &root);
            let mut titles: Vec<&str> = candidates.iter().map(|c| c.title.as_str()).collect();
            titles.sort();
            assert_eq!(titles, listed, "{with_saves:?}");

            // Each one pulls into its own title, which syncs with the folder it came from.
            let mut homes = std::collections::HashSet::new();
            for candidate in &candidates {
                let pulled = pull_icloud_game_with_options(&root, &candidate.folder_name, &temp.path().join("library"), &temp.path().join("app"), None, None, |_, _| {})
                    .await
                    .unwrap()
            .game;
                assert!(homes.insert(pulled.path.clone()), "{}", pulled.title);
                assert_eq!(resolve_spark_game_saves_dir(&root, &pulled.title, &[]), root.join(&candidate.folder_name), "{}", pulled.title);
            }

            // A title in the library takes the one folder it syncs with.
            let game = library_game(&root, temp.path(), "Paper Moon").await;
            let synced = resolve_spark_game_saves_dir(&root, "Paper Moon", std::slice::from_ref(&game.title));
            for candidate in scan_icloud_candidates(std::slice::from_ref(&game), &root) {
                assert_eq!(candidate.already_in_library, root.join(&candidate.folder_name) == synced, "{}", candidate.folder_name);
            }
        }
    }

    #[test]
    fn a_sync_says_when_it_makes_a_new_folder() {
        let temp = tempfile::tempdir().unwrap();
        let (root, local) = (temp.path().join("Spark"), temp.path().join("local"));
        fs::create_dir_all(&local).unwrap();
        fs::write(local.join("1-1-LT1.save"), b"save").unwrap();
        fs::create_dir_all(&root).unwrap();
        let sync = || {
            let remote = resolve_spark_game_saves_dir(&root, "Re:Wind", &[]);
            sync_title_with_spark(&both(&local, &root), &local, None, &remote, &Restored::new()).unwrap().message
        };
        let note = "Made a new folder, “Re_Wind”; to use one you already have, rename the title to match it.";
        assert!(sync().ends_with(note));
        assert_eq!(sync(), "No changes to sync.");
    }

    #[tokio::test]
    async fn only_a_saved_address_links_a_spark_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Spark");
        for folder in ["TheLanternKeeper", "SongOfTheTides"] {
            fs::create_dir_all(root.join(folder).join("saves")).unwrap();
            fs::write(root.join(folder).join("saves").join("1-1-LT1.save"), b"save").unwrap();
        }
        let library = temp.path().join("library");
        let app_data = temp.path().join("app");

        let unlinked = pull_icloud_game_with_options(&root, "TheLanternKeeper", &library, &app_data, None, None, |_, _| {})
            .await
            .unwrap()
            .game;
        assert_eq!((unlinked.title.as_str(), unlinked.itch_url.as_deref()), ("The Lantern Keeper", None));

        let mut linked = unlinked.clone();
        linked.title = "the lantern keeper".into();
        linked.itch_url = Some("https://example.com/lantern".into());
        let candidates = scan_icloud_candidates(std::slice::from_ref(&linked), &root);
        let found: Vec<_> = candidates
            .iter()
            .map(|c| (c.folder_name.as_str(), c.title.as_str(), c.itch_url.as_deref(), c.already_in_library))
            .collect();
        assert_eq!(found, [
            ("SongOfTheTides", "Song of the Tides", None, false),
            ("TheLanternKeeper", "The Lantern Keeper", Some("https://example.com/lantern"), true),
        ]);

        let again = pull_icloud_game_with_options(&root, "TheLanternKeeper", &library, &app_data, None, Some(&linked), |_, _| {})
            .await
            .unwrap()
            .game;
        assert_eq!((again.title, again.itch_url), (linked.title, linked.itch_url));
    }

    #[tokio::test]
    async fn a_failed_download_is_reported_and_its_saves_are_copied() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Spark");
        let mut linked = library_game(&root, temp.path(), "The Lantern Keeper").await;
        fs::create_dir_all(root.join("TheLanternKeeper")).unwrap();
        fs::write(root.join("TheLanternKeeper/1-1-LT1.save"), b"save").unwrap();
        // Refused before anything is asked of the network.
        linked.itch_url = Some("https://example.com/lantern".into());
        let (library, app_data) = (temp.path().join("library"), temp.path().join("app"));

        let mut report = PullReport::default();
        for (download, title) in [(true, "The Lantern Keeper"), (false, "Saves only")] {
            let pulled = pull_icloud_game_with_options(&root, "TheLanternKeeper", &library, &app_data, download.then(|| Cancel::new(None)).as_ref(), Some(&linked), |_, _| {})
                .await
                .unwrap();
            assert!(pulled.game.missing_build);
            assert!(Path::new(&pulled.game.path).join("game/saves/1-1-LT1.save").is_file());
            report.add(title.into(), Ok(pulled.download));
        }
        report.add("Colors of Dawn".into(), Ok(Some(Ok(()))));
        report.add("Paths Not Taken".into(), Err("No folder".into()));

        assert_eq!((report.copied, report.downloaded), (3, 1));
        // A title that was removed meanwhile is new again.
        report.note_added(Some(&linked.id), &linked);
        for (id, was) in [("new", None), ("again", Some("removed"))] {
            report.note_added(was, &Game { id: id.into(), ..linked.clone() });
        }
        assert_eq!(report.added, ["new", "again"]);
        let failed: Vec<_> = report.failed.iter().map(|f| (f.title.as_str(), f.saves_copied)).collect();
        assert_eq!(failed, [("The Lantern Keeper", true), ("Paths Not Taken", false)]);
        assert!(report.failed.iter().all(|f| !f.reason.is_empty()));
    }

    // The name tells the interface that this cover can be a spoiler.
    #[tokio::test]
    async fn a_cover_from_a_save_is_named_after_a_new_id_and_is_a_png() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Spark");
        fs::create_dir_all(root.join("Paper Boat")).unwrap();
        let mut save = zip::ZipWriter::new(fs::File::create(root.join("Paper Boat/1-1-LT1.save")).unwrap());
        save.start_file("screenshot.png", zip::write::SimpleFileOptions::default()).unwrap();
        std::io::Write::write_all(&mut save, b"picture").unwrap();
        save.finish().unwrap();
        let app_data = temp.path().join("app");
        let game = pull_icloud_game_with_options(&root, "Paper Boat", &temp.path().join("library"), &app_data, None, None, |_, _| {})
            .await
            .unwrap()
            .game;
        assert!(Uuid::parse_str(&game.id).is_ok());
        let cover = app_data.join("covers").join(format!("{}.png", game.id));
        assert_eq!(game.cover_image.as_deref(), cover.to_str());
    }

    #[tokio::test]
    async fn copying_all_saves_is_about_the_titles_that_are_new() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Spark");
        for folder in ["Paper Boat", "Paper Kite", "Paper Moon"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            fs::write(root.join(folder).join("1-1-LT1.save"), b"save").unwrap();
        }
        let saves_only = library_game(&root, temp.path(), "Paper Boat").await;
        let mut installed = library_game(&root, temp.path(), "Paper Kite").await;
        installed.path = temp.path().join("installed").to_string_lossy().into_owned();
        fs::create_dir_all(temp.path().join("installed/game")).unwrap();
        fs::write(temp.path().join("installed/game/script.rpyc"), b"").unwrap();

        let candidates = scan_icloud_candidates(&[saves_only, installed], &root);
        let all = |download: bool| -> Vec<&str> {
            candidates.iter().filter(|c| pulls_with_all(c, download)).map(|c| c.title.as_str()).collect()
        };
        assert_eq!(all(false), ["Paper Moon"]);
        assert_eq!(all(true), ["Paper Boat", "Paper Moon"]);
    }

    #[test]
    fn test_sync_bidirectional() {
        let temp = tempfile::tempdir().unwrap();
        let local = temp.path().join("local_saves");
        let remote = temp.path().join("remote_saves");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&remote).unwrap();

        fs::write(local.join("1-1-LT1.save"), b"local save slot 1").unwrap();
        fs::write(remote.join("2-1-LT1.save"), b"remote save slot 2").unwrap();

        let result = sync_with_spark(&both(&local, &remote), &local, &remote).unwrap();
        assert_eq!(result.pushed, 1);
        assert_eq!(result.pulled, 1);
        assert!(local.join("2-1-LT1.save").exists());
        assert!(remote.join("1-1-LT1.save").exists());
    }

    #[test]
    fn sync_checks_content_even_when_metadata_is_misleading() {
        use std::time::{Duration, UNIX_EPOCH};
        let local = tempfile::tempdir().unwrap();
        let remote = tempfile::tempdir().unwrap();
        let a = local.path().join("1.save");
        let b = remote.path().join("1.save");
        let write = |path: &Path, bytes: &[u8], seconds| {
            fs::write(path, bytes).unwrap();
            fs::File::options().write(true).open(path).unwrap()
                .set_modified(UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
        };
        write(&a, b"abc", 1000);
        write(&b, b"abc", 2000);
        let sync = || sync_with_spark(&both(local.path(), remote.path()), local.path(), remote.path()).unwrap();
        let result = sync();
        assert_eq!((result.unchanged, result.pulled, result.pushed, result.conflicts), (1, 0, 0, 0));
        write(&b, b"xyz", 1000);
        assert_eq!(sync().conflicts, 1);
        assert_eq!(fs::read(&a).unwrap(), b"abc");
        assert_eq!(fs::read(&b).unwrap(), b"xyz");
        write(&b, b"xyz", 2000);
        assert_eq!(sync().pulled, 1);
        assert_eq!(fs::read(local.path().join("1.save.conflict_local_1000")).unwrap(), b"abc");
        assert_eq!(sync().unchanged, 1);
    }

    #[test]
    fn test_diff_save_slots() {
        let temp = tempfile::tempdir().unwrap();
        let remote = temp.path().join("remote_saves");
        fs::create_dir_all(&remote).unwrap();

        // Create remote save
        fs::write(remote.join("1-1-LT1.save"), b"remote data").unwrap();
        fs::write(remote.join("remote-only-1.save"), b"spark only data").unwrap();

        let local = temp.path().join("1-1-LT1.save");
        fs::write(&local, b"remote data").unwrap();
        let mut local_slots = vec![
            crate::saves::SaveSlot {
                id: "s1".into(),
                game_id: "g1".into(),
                slot_name: "1-1-LT1.save".into(),
                file_path: local.to_string_lossy().into_owned(),
                screenshot: None,
                timestamp: "2026-11-07T12:00:00Z".into(),
                is_backup: false,
                display_name: Some("Slot 1-1".into()),
                kind: "manual".into(),
                size_bytes: 100,
                play_time_secs: None,
                load_slot_id: Some("1-1".into()),
                save_dir: None,
                page_name: None,
            },
            crate::saves::SaveSlot {
                id: "s2".into(),
                game_id: "g1".into(),
                slot_name: "local-only-1.save".into(),
                file_path: "/dummy/local-only-1.save".into(),
                screenshot: None,
                timestamp: "2026-11-07T12:00:00Z".into(),
                is_backup: false,
                display_name: Some("Local Only".into()),
                kind: "manual".into(),
                size_bytes: 50,
                play_time_secs: None,
                load_slot_id: Some("local-only-1".into()),
                save_dir: None,
                page_name: None,
            },
        ];

        let diffs = diff_save_slots(&both(temp.path(), &remote), &local_slots, &remote, "g1", None, &Restored::new());
        assert_eq!(diffs.len(), 3);

        let local_only = diffs.iter().find(|d| d.slot_key == "local-only-1").unwrap();
        assert_eq!(local_only.status, "local_only");

        let spark_only = diffs.iter().find(|d| d.slot_key == "remote-only-1").unwrap();
        assert_eq!(spark_only.status, "spark_only");

        let paired = diffs.iter().find(|d| d.slot_key == "1-1").unwrap();
        assert!(paired.local_slot.is_some());
        assert!(paired.remote_slot.is_some());
        assert_eq!(paired.status, "in_sync");
        local_slots[0].timestamp = paired.remote_slot.as_ref().unwrap().timestamp.clone();
        fs::write(&local, b"other bytes").unwrap();
        let changed = diff_save_slots(&both(temp.path(), &remote), &local_slots, &remote, "g1", None, &Restored::new());
        assert_eq!(changed[0].status, "conflict");
        fs::remove_file(local).unwrap();
        assert_eq!(diff_save_slots(&both(temp.path(), &remote), &local_slots, &remote, "g1", None, &Restored::new())[0].status, "unreadable");
    }

    #[test]
    fn test_choose_version() {
        let temp = tempfile::tempdir().unwrap();
        let local = temp.path().join("local");
        let remote = temp.path().join("remote");
        fs::create_dir_all(&local).unwrap();
        fs::create_dir_all(&remote).unwrap();

        fs::write(remote.join("1-1-LT1.save"), b"remote content").unwrap();

        let pull_res = choose_version(&both(&local, &remote), std::slice::from_ref(&local), &remote, "1-1", "pull_spark");
        assert!(pull_res.is_ok());
        assert_eq!(fs::read(local.join("1-1-LT1.save")).unwrap(), b"remote content");

        fs::write(local.join("1-1-LT1.save"), b"updated local content").unwrap();
        let push_res = choose_version(&both(&local, &remote), std::slice::from_ref(&local), &remote, "1-1", "push_local");
        assert!(push_res.is_ok());
        assert_eq!(fs::read(remote.join("1-1-LT1.save")).unwrap(), b"updated local content");
    }

    #[test]
    fn test_find_slot_dir_secondary_directory() {
        let temp = tempfile::tempdir().unwrap();
        let primary = temp.path().join("sandbox");
        let secondary = temp.path().join("in_tree");
        let remote = temp.path().join("remote");
        fs::create_dir_all(&primary).unwrap();
        fs::create_dir_all(&secondary).unwrap();
        fs::create_dir_all(&remote).unwrap();

        fs::write(secondary.join("2-1-LT1.save"), b"secondary save").unwrap();

        let dirs = vec![primary.clone(), secondary.clone()];
        let found = find_slot_dir(&both(&primary, &secondary), &dirs, "2-1").expect("should find slot in secondary dir");
        assert_eq!(found, secondary);

        let push_res = choose_version(&both(&primary, &secondary).and(&remote), &dirs, &remote, "2-1", "push_local");
        assert!(push_res.is_ok());
        assert_eq!(fs::read(remote.join("2-1-LT1.save")).unwrap(), b"secondary save");
    }

    #[test]
    fn test_cloud_playtime_extraction_and_reconciliation() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let temp = tempfile::tempdir().unwrap();
        let remote = temp.path().join("remote_game");
        fs::create_dir_all(&remote).unwrap();

        // 1. Create a zip save file with Ren'Py json metadata
        let save_path = remote.join("1-1-LT1.save");
        let file = fs::File::create(&save_path).unwrap();
        let mut zip = zip::ZipWriter::new(file);
        zip.start_file("json", SimpleFileOptions::default()).unwrap();
        zip.write_all(br#"{"_game_runtime": 1800.5, "_ctime": 1793256751.0, "_save_name": "Chapter 2"}"#).unwrap();
        zip.finish().unwrap();

        // 2. Test extraction
        let info = extract_playtime_from_save(&both(&remote, &remote), &save_path).expect("extracted playtime info");
        assert_eq!(info.runtime_secs, 1801);
        assert_eq!(info.timestamp_secs, 1793256751);
        assert_eq!(info.save_name.as_deref(), Some("Chapter 2"));

        // 3. Test scan_highest_cloud_playtime
        let highest = scan_highest_cloud_playtime(&both(&remote, &remote), &remote).expect("highest cloud playtime");
        assert_eq!(highest.runtime_secs, 1801);

        // 4. Test database sync
        let conn = crate::db::init_db(temp.path()).unwrap();
        let game = Game {
            id: "test_game_1".into(),
            title: "Test Novel".into(),
            path: temp.path().join("local_game").to_string_lossy().into(),
            engine: "renpy".into(),
            cover_image: None,
            vndb_id: None,
            status: "reading".into(),
            dev_status: "in_development".into(),
            rating: None,
            notes: None,
            date_added: Utc::now().to_rfc3339(),
            last_played: None,
            play_time_secs: 600,
            version: None,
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
            managed_install: false,
            block_network: false,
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
            keep_old_versions: None,
            route_tracking_mode: None,
            length_override_minutes: None,
            script_length_minutes: None,
            script_word_count: None,
            progress_offset_minutes: None,
            route_spoiler_policy: None,
            tags: vec![],
        };
        crate::db::add_game(&conn, &game).unwrap();

        // Reconcile: 1801 cloud vs 600 local => delta of 1201s
        let session = sync_game_cloud_playtime(&conn, "test_game_1", &remote, sync_source_label(None))
            .unwrap()
            .expect("created session");
        assert_eq!(session.duration_secs, 1201);
        assert!(session.notes.as_ref().unwrap().contains("Synced from Spark iOS iCloud"));

        // Verify updated game in DB
        let updated_game = crate::db::get_game(&conn, "test_game_1").unwrap().unwrap();
        assert_eq!(updated_game.play_time_secs, 1801);

        // Re-running sync should detect no new time (idempotent)
        let second_sync = sync_game_cloud_playtime(&conn, "test_game_1", &remote, sync_source_label(None)).unwrap();
        assert!(second_sync.is_none());
    }

    /// Two versions of one game, or two games of one name.
    #[tokio::test]
    async fn titles_that_share_a_sync_folder_are_refused_and_counted_for_neither() {
        use std::io::Write;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Spark");
        let base = library_game(&root, temp.path(), "Paper Lantern").await;
        let entry = |id: &str, title: &str| Game { id: id.into(), title: title.into(), play_time_secs: 0, ..base.clone() };
        let refused = |one: &str, two: &str| {
            let games = [entry("one", one), entry("two", two)];
            let results = games.each_ref().map(|game| check_own_folder(game, &games).is_err());
            assert_eq!(results[0], results[1], "{one}, {two}");
            results[0]
        };
        for (one, two) in [("Paper Lantern", "Paper Lantern"), ("Paper Lantern", "paper lantern "), ("Day/Night", "Day_Night")] {
            assert!(refused(one, two), "{one}, {two}");
        }
        assert!(!refused("Paper Lantern", "Paper Lantern 2"));
        assert!(!refused("Day/Night", "Day Night"));
        // Only Ren'Py titles are synced.
        let other_engine = Game { engine: "unity".into(), ..entry("two", "Paper Lantern") };
        assert_eq!(check_own_folder(&entry("one", "Paper Lantern"), &[entry("one", "Paper Lantern"), other_engine]), Ok(()));

        let saves = root.join("Paper Lantern");
        fs::create_dir_all(&saves).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(saves.join("1-1-LT1.save")).unwrap());
        zip.start_file("json", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(br#"{"_game_runtime": 1800, "_ctime": 1793256751.0}"#).unwrap();
        zip.finish().unwrap();
        let conn = crate::db::init_db(temp.path()).unwrap();
        for id in ["one", "two"] {
            crate::db::add_game(&conn, &entry(id, "Paper Lantern")).unwrap();
        }
        let counted = |id: Option<&str>| reconcile_reading_time(&conn, &root, id, "Spark").unwrap().sessions_created;
        assert_eq!((counted(Some("one")), counted(None)), (0, 0));
        // Once the reader has named them apart, the folder has one owner.
        crate::db::update_game(&conn, &entry("two", "Paper Lantern 2")).unwrap();
        assert_eq!((counted(Some("two")), counted(None)), (0, 1));
    }

    #[test]
    fn imported_reading_time_names_the_sync_destination() {
        // The journal tags sessions by this prefix, so an external folder must never read as Spark.
        assert_eq!(sync_source_label(Some("/Volumes/NAS/saves")), "external folder");
        assert_eq!(sync_source_label(None), "Spark iOS iCloud");
    }
}
