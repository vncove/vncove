use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::cores::host::is_helper_program;
use crate::db::Game;
use crate::engine::Engine;
use crate::game_files::{chosen, GameFiles};
use crate::scanner::{
    detect_engine, is_app_bundle, is_junk_name, is_locked_zip, resolve_game_root, title_extract, LOCKED_ZIP,
};

/// Maximum directory depth when recursively scanning a root folder.
const MAX_SCAN_DEPTH: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchScanCandidate {
    pub id: String,
    pub source_path: String,
    pub relative_path: String,
    pub is_zip: bool,
    pub title: String,
    pub version: Option<String>,
    pub engine: String,
    pub query_titles: Vec<String>,
    /// "high" for recognized engines or .app bundles, "low" for generic executable folders.
    pub confidence: String,
    /// "new" | "already_installed" | "update" | "demo_upgrade" | "demo_companion" | "locked"
    pub status: String,
    pub matched_game_id: Option<String>,
    pub matched_game_title: Option<String>,
    pub match_reason: Option<String>,
    /// The title that has only the saves of this game, for the reader to agree to.
    pub joins: Option<JoinTarget>,
    pub duplicate_in_batch: bool,
    pub selected_by_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinTarget {
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchScanProgress {
    pub scan_id: String,
    pub scanned_dirs: u64,
    pub found_count: u64,
    pub unsupported_archives: u64,
    pub current_path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchScanSummary {
    pub scan_id: String,
    pub candidates: Vec<BatchScanCandidate>,
    pub unsupported_archives: Vec<String>,
    pub scanned_dirs: u64,
    pub cancelled: bool,
}

/// Extra directory names that are common inside VN collections but never standalone games.
fn is_skip_dir_name(name: &str) -> bool {
    if is_junk_name(name) {
        return true;
    }
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "saves"
            | "save"
            | "savedata"
            | "backups"
            | "backup"
            | "screenshots"
            | "screenshot"
            | "ost"
            | "soundtrack"
            | "soundtracks"
            | "artbook"
            | "artbooks"
            | "wallpapers"
            | "walkthrough"
            | "walkthroughs"
            | "guides"
            | "patches"
            | "patch"
            | "node_modules"
            | "target"
            | "__pycache__"
    )
}

/// Whether a folder that no engine recognizes is a game by the program in it. A program with a name
/// like `install.exe` or `Crash Course.exe` can be either, so it counts unless a game is further in.
pub(super) fn has_launchable_file(dir: &Path) -> bool {
    let is_clear = |program: &PathBuf| {
        let name = program.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
        !["install", "unins", "crash", "redist"].iter().any(|part| name.contains(part))
    };
    let programs = programs_in(dir);
    programs.iter().any(is_clear) || (!programs.is_empty() && !child_dirs(dir).iter().any(|child| holds_program(child)))
}

fn programs_in(dir: &Path) -> Vec<PathBuf> {
    let mut programs: Vec<PathBuf> = GameFiles::title(dir).items(dir).iter().filter(|item| item.is_file()).map(|item| item.path()).collect();
    programs.retain(|path| {
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        matches!(ext.as_str(), "exe" | "sh" | "x86_64" | "arm64" | "appimage") && !is_helper_program(path)
    });
    programs
}

fn child_dirs(dir: &Path) -> Vec<PathBuf> {
    let items = GameFiles::title(dir).items(dir);
    items.iter().filter(|item| item.is_dir() && !is_junk_name(&item.name())).map(|item| item.path()).collect()
}

/// Whether there is a program in this folder, or in the one that it only wraps.
fn holds_program(dir: &Path) -> bool {
    !programs_in(dir).is_empty() || matches!(child_dirs(dir).as_slice(), [only] if holds_program(only))
}

/// Check whether any immediate child directory is itself a recognized game or app bundle.
/// Used so a parent folder that happens to contain a loose helper `.exe` doesn't swallow
/// multiple real games underneath it.
fn has_game_child_dir(dir: &Path) -> bool {
    let is_game = detect_engine(dir) != Engine::Other;
    for item in GameFiles::title(dir).items(dir).iter().filter(|item| item.is_dir()) {
        let p = item.path();
        // Browser games keep their pages in `www`, which looks like a game by itself.
        if is_skip_dir_name(&item.name()) || (is_game && item.name().eq_ignore_ascii_case("www")) {
            continue;
        }
        if is_app_bundle(&p) || detect_engine(&p) != Engine::Other {
            return true;
        }
    }
    false
}

fn canonical_lower(path: &Path) -> String {
    let canon = chosen::real(path).unwrap_or_else(|_| path.to_path_buf());
    canon.to_string_lossy().to_lowercase()
}

/// Pre-indexed view of existing library games for O(1) duplicate/update matching.
struct LibraryIndex<'a> {
    by_path: HashMap<String, &'a Game>,
    path_entries: Vec<(String, &'a Game)>,
    by_title_key: HashMap<String, &'a Game>,
    by_base_key: HashMap<String, (&'a Game, bool)>,
}

impl<'a> LibraryIndex<'a> {
    fn new(games: &'a [Game]) -> Self {
        let mut by_path = HashMap::with_capacity(games.len());
        let mut path_entries = Vec::with_capacity(games.len());
        let mut by_title_key = HashMap::with_capacity(games.len());
        let mut by_base_key = HashMap::with_capacity(games.len());

        for g in games {
            let p_norm = canonical_lower(Path::new(&g.path));
            if !p_norm.is_empty() {
                by_path.insert(p_norm.clone(), g);
                path_entries.push((p_norm, g));
            }
            let tk = title_extract::normalize_key(&g.title);
            if tk.len() >= 3 {
                by_title_key.entry(tk).or_insert(g);
            }
            let (base, is_demo) = title_extract::parse_title_demo_status(&g.title);
            let bk = title_extract::normalize_key(&base);
            if bk.len() >= 3 {
                by_base_key.entry(bk).or_insert((g, is_demo));
            }
        }

        Self {
            by_path,
            path_entries,
            by_title_key,
            by_base_key,
        }
    }

    fn classify(
        &self,
        source_path: &Path,
        title: &str,
        version: Option<&str>,
    ) -> (String, Option<String>, Option<String>, Option<String>) {
        let src_norm = canonical_lower(source_path);
        if !src_norm.is_empty() {
            if let Some(g) = self.by_path.get(&src_norm) {
                return (
                    "already_installed".into(),
                    Some(g.id.clone()),
                    Some(g.title.clone()),
                    Some("Same folder is already in your library".into()),
                );
            }
            for (g_norm, g) in &self.path_entries {
                if src_norm.starts_with(&format!("{g_norm}/"))
                    || g_norm.starts_with(&format!("{src_norm}/"))
                    || src_norm.starts_with(&format!("{g_norm}\\"))
                    || g_norm.starts_with(&format!("{src_norm}\\"))
                {
                    return (
                        "already_installed".into(),
                        Some(g.id.clone()),
                        Some(g.title.clone()),
                        Some("Same folder is already in your library".into()),
                    );
                }
            }
        }

        // Demo vs Full Release
        let (req_base, req_is_demo) = title_extract::parse_title_demo_status(title);
        let req_base_key = title_extract::normalize_key(&req_base);
        if req_base_key.len() >= 3 {
            if let Some((g, g_is_demo)) = self.by_base_key.get(&req_base_key) {
                if *g_is_demo && !req_is_demo {
                    return (
                        "demo_upgrade".into(),
                        Some(g.id.clone()),
                        Some(g.title.clone()),
                        Some(format!("Full release of demo '{}'", g.title)),
                    );
                }
                if !*g_is_demo && req_is_demo {
                    return (
                        "demo_companion".into(),
                        Some(g.id.clone()),
                        Some(g.title.clone()),
                        Some(format!("Demo of '{}' (already in library)", g.title)),
                    );
                }
            }
        }

        // Exact normalized title match
        let tk = title_extract::normalize_key(title);
        if tk.len() >= 3 {
            if let Some(g) = self.by_title_key.get(&tk) {
                if let (Some(nv), Some(ov)) = (version, g.version.as_deref()) {
                    if !nv.is_empty() && !ov.is_empty() && nv != ov {
                        return (
                            "update".into(),
                            Some(g.id.clone()),
                            Some(g.title.clone()),
                            Some(format!("Update for '{}' (installed v{ov} → v{nv})", g.title)),
                        );
                    }
                }
                return (
                    "already_installed".into(),
                    Some(g.id.clone()),
                    Some(g.title.clone()),
                    Some("Same title is already in your library".into()),
                );
            }
        }

        ("new".into(), None, None, None)
    }
}

fn make_relative_display(path: &Path, root: &Path) -> String {
    if let Ok(rel) = path.strip_prefix(root) {
        let s = rel.to_string_lossy().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string())
}

fn build_dir_candidate(
    dir: &Path,
    root: &Path,
    engine: Engine,
    confidence: &str,
    index: &LibraryIndex<'_>,
) -> BatchScanCandidate {
    let (title, query_titles) = title_extract::discover_title(dir, &engine);
    let version = title_extract::discover_version(dir, &engine);
    let (status, matched_game_id, matched_game_title, match_reason) =
        index.classify(dir, &title, version.as_deref());
    let selected_by_default = status == "new" && confidence == "high";
    BatchScanCandidate {
        id: canonical_lower(dir),
        source_path: dir.to_string_lossy().into_owned(),
        relative_path: make_relative_display(dir, root),
        is_zip: false,
        title,
        version,
        engine: engine.as_str().to_string(),
        query_titles,
        confidence: confidence.to_string(),
        status,
        matched_game_id,
        matched_game_title,
        match_reason,
        joins: None,
        duplicate_in_batch: false,
        selected_by_default,
    }
}

fn build_zip_candidate(
    zip_path: &Path,
    root: &Path,
    index: &LibraryIndex<'_>,
) -> BatchScanCandidate {
    let (title, query_titles, version) = title_extract::discover_title_and_version_zip(zip_path);
    let engine = crate::cores::detect_engine_zip(zip_path);
    let confidence = if engine != Engine::Other {
        "high"
    } else {
        "low"
    };
    let locked = chosen::open(zip_path).ok().and_then(|file| zip::ZipArchive::new(file).ok()).is_some_and(|mut zip| is_locked_zip(&mut zip));
    let (status, matched_game_id, matched_game_title, match_reason) = if locked {
        ("locked".into(), None, None, Some(LOCKED_ZIP.into()))
    } else {
        index.classify(zip_path, &title, version.as_deref())
    };
    // ZIPs explicitly dropped or inside a VN folder are usually intentional; select high-confidence new zips by default.
    let selected_by_default = status == "new" && confidence == "high";
    BatchScanCandidate {
        id: canonical_lower(zip_path),
        source_path: zip_path.to_string_lossy().into_owned(),
        relative_path: make_relative_display(zip_path, root),
        is_zip: true,
        title,
        version,
        engine: engine.as_str().to_string(),
        query_titles,
        confidence: confidence.to_string(),
        status,
        matched_game_id,
        matched_game_title,
        match_reason,
        joins: None,
        duplicate_in_batch: false,
        selected_by_default,
    }
}

/// Quick heuristic: returns true if `path` is a directory that isn't itself a single game
/// and appears to hold 2+ games or ZIP archives (e.g. a user dropping their `VisualNovels/` folder).
pub fn is_multi_game_folder(path: &Path) -> bool {
    if !chosen::is_dir(path) || is_app_bundle(path) {
        return false;
    }
    if detect_engine(path) != Engine::Other && !has_game_child_dir(path) {
        return false;
    }
    let mut found = 0usize;
    let Ok(walk) = GameFiles::default().and(path).walk(path) else { return false };
    let mut it = walk
        .min_depth(1)
        .max_depth(3)
        .into_iter();
    while let Some(entry) = it.next() {
        let Ok(entry) = entry else { continue };
        let p = entry.path();
        let name = entry.file_name().to_string_lossy();
        if entry.file_type().is_dir() {
            if is_skip_dir_name(&name) {
                it.skip_current_dir();
                continue;
            }
            if is_app_bundle(p) || detect_engine(p) != Engine::Other {
                found += 1;
                if found >= 2 {
                    return true;
                }
                it.skip_current_dir();
            }
        } else if entry.file_type().is_file() {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "zip" {
                found += 1;
                if found >= 2 {
                    return true;
                }
            }
        }
    }
    false
}

/// Discover all visual novel candidates across one or more user-selected folders or files.
///
/// Uses top-down boundary detection so a recognized game folder or `.app` bundle is emitted
/// once and never descended into, while parent organizational folders (e.g. `VNs/Completed/`)
/// are traversed up to `MAX_SCAN_DEPTH`.
pub fn discover_batch_sources<FI, FP>(
    roots: &[PathBuf],
    existing_games: &[Game],
    scan_id: &str,
    cancel: &Arc<AtomicBool>,
    mut on_item: FI,
    mut on_progress: FP,
) -> BatchScanSummary
where
    FI: FnMut(&BatchScanCandidate),
    FP: FnMut(&BatchScanProgress),
{
    let index = LibraryIndex::new(existing_games);
    let mut candidates: Vec<BatchScanCandidate> = Vec::new();
    let mut unsupported_archives: Vec<String> = Vec::new();
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut scanned_dirs: u64 = 0;

    for root in roots {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        if !chosen::exists(root) {
            continue;
        }

        // Direct file input (e.g. multi-drop of ZIP files)
        if chosen::is_file(root) {
            let ext = root
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "zip" {
                let key = canonical_lower(root);
                if seen_paths.insert(key) {
                    let cand = build_zip_candidate(root, root, &index);
                    on_item(&cand);
                    candidates.push(cand);
                }
            } else if matches!(ext.as_str(), "rar" | "7z") {
                unsupported_archives.push(root.to_string_lossy().into_owned());
            }
            continue;
        }

        // If the selected root itself is an .app bundle or directly a game with no game children,
        // emit it directly.
        if is_app_bundle(root) {
            let key = canonical_lower(root);
            if seen_paths.insert(key) {
                let engine = detect_engine(root);
                let cand = build_dir_candidate(root, root, engine, "high", &index);
                on_item(&cand);
                candidates.push(cand);
            }
            continue;
        }

        let root_engine = detect_engine(root);
        if root_engine != Engine::Other && !has_game_child_dir(root) {
            let resolved = resolve_game_root(root);
            let key = canonical_lower(&resolved);
            if seen_paths.insert(key) {
                let eng = detect_engine(&resolved);
                let cand = build_dir_candidate(&resolved, root, eng, "high", &index);
                on_item(&cand);
                candidates.push(cand);
            }
            continue;
        }

        // Walk top-down
        let Ok(walk) = GameFiles::default().and(root).walk(root) else { continue };
        let mut it = walk
            .min_depth(1)
            .max_depth(MAX_SCAN_DEPTH)
            .into_iter();

        while let Some(entry) = it.next() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy();

            if entry.file_type().is_dir() {
                if is_skip_dir_name(&file_name) {
                    it.skip_current_dir();
                    continue;
                }

                scanned_dirs += 1;
                if scanned_dirs == 1 || scanned_dirs.is_multiple_of(15) {
                    on_progress(&BatchScanProgress {
                        scan_id: scan_id.to_string(),
                        scanned_dirs,
                        found_count: candidates.len() as u64,
                        unsupported_archives: unsupported_archives.len() as u64,
                        current_path: make_relative_display(path, root),
                    });
                }

                // 1. macOS .app bundle boundary
                if is_app_bundle(path) {
                    let key = canonical_lower(path);
                    if seen_paths.insert(key) {
                        let engine = detect_engine(path);
                        let cand = build_dir_candidate(path, root, engine, "high", &index);
                        on_item(&cand);
                        candidates.push(cand);
                    }
                    it.skip_current_dir();
                    continue;
                }

                // 2. Recognized game engine boundary
                let engine = detect_engine(path);
                if engine != Engine::Other {
                    let key = canonical_lower(path);
                    if seen_paths.insert(key) {
                        let cand = build_dir_candidate(path, root, engine, "high", &index);
                        on_item(&cand);
                        candidates.push(cand);
                    }
                    it.skip_current_dir();
                    continue;
                }

                // 3. Generic folder with a launchable executable (and no game children)
                if has_launchable_file(path) && !has_game_child_dir(path) {
                    let key = canonical_lower(path);
                    if seen_paths.insert(key) {
                        let cand = build_dir_candidate(path, root, Engine::Other, "low", &index);
                        on_item(&cand);
                        candidates.push(cand);
                    }
                    it.skip_current_dir();
                    continue;
                }
            } else if entry.file_type().is_file() {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if ext == "zip" {
                    let key = canonical_lower(path);
                    if seen_paths.insert(key) {
                        let cand = build_zip_candidate(path, root, &index);
                        on_item(&cand);
                        candidates.push(cand);
                    }
                } else if matches!(ext.as_str(), "rar" | "7z") {
                    unsupported_archives.push(path.to_string_lossy().into_owned());
                }
            }
        }
    }

    // Mark intra-batch collisions (e.g. MyVN-0.8 and MyVN-0.9 in the same scan).
    // Keep only the first occurrence selected by default so users don't import duplicates.
    let mut title_counts: HashMap<String, usize> = HashMap::new();
    for c in &candidates {
        let key = title_extract::normalize_key(&c.title);
        if key.len() >= 3 {
            *title_counts.entry(key).or_insert(0) += 1;
        }
    }
    let mut first_selected: HashSet<String> = HashSet::new();
    for c in &mut candidates {
        let waiting = crate::imports::waiting_title(&c.title, &c.engine, None, existing_games);
        c.joins = waiting.map(|game| JoinTarget { id: game.id.clone(), title: game.title.clone() });
        let key = title_extract::normalize_key(&c.title);
        if key.len() >= 3 && title_counts.get(&key).copied().unwrap_or(0) > 1 {
            c.duplicate_in_batch = true;
            if c.selected_by_default && !first_selected.insert(key) {
                c.selected_by_default = false;
            }
        }
    }

    // Sort: new high-confidence first, then updates/demo upgrades, then low-confidence, then already installed or locked
    candidates.sort_by(|a, b| {
        let rank = |c: &BatchScanCandidate| -> u8 {
            match (c.status.as_str(), c.confidence.as_str()) {
                ("new", "high") => 0,
                ("demo_upgrade", _) | ("update", _) => 1,
                ("new", _) => 2,
                ("demo_companion", _) => 3,
                _ => 4,
            }
        };
        rank(a)
            .cmp(&rank(b))
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });

    BatchScanSummary {
        scan_id: scan_id.to_string(),
        candidates,
        unsupported_archives,
        scanned_dirs,
        cancelled: cancel.load(Ordering::Relaxed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_renpy_game(dir: &Path, name: &str) {
        fs::create_dir_all(dir.join("game")).unwrap();
        fs::create_dir_all(dir.join("renpy")).unwrap();
        fs::write(
            dir.join("game").join("options.rpy"),
            format!("define config.name = _(\"{name}\")\ndefine config.version = \"1.0\"\n"),
        )
        .unwrap();
        fs::write(dir.join("game").join("script.rpyc"), b"rpyc").unwrap();
    }

    fn make_rpgmaker_game(dir: &Path, title: &str) {
        let www = dir.join("www");
        fs::create_dir_all(www.join("data")).unwrap();
        fs::create_dir_all(www.join("js")).unwrap();
        fs::write(
            www.join("data").join("System.json"),
            format!(r#"{{"gameTitle":"{title}"}}"#),
        )
        .unwrap();
        fs::write(www.join("js").join("rpg_core.js"), b"//").unwrap();
    }

    fn dummy_game(id: &str, title: &str, path: &Path, version: Option<&str>) -> Game {
        Game {
            id: id.into(),
            title: title.into(),
            path: path.to_string_lossy().into_owned(),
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
            version: version.map(String::from),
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
    fn discovers_nested_multi_engine_library_and_skips_junk() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        // Organized in genre/status subfolders
        make_renpy_game(&root.join("Reading").join("AlphaVN"), "Alpha Story");
        make_rpgmaker_game(&root.join("Backlog").join("BetaRPG"), "Beta Quest");

        // A Ren'Py ZIP archive
        let zip_path = root.join("GammaVN-1.2.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("GammaVN/game/script.rpyc", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
        }

        // Unsupported archive should be reported, not crash
        fs::write(root.join("Delta.rar"), b"rar").unwrap();

        // Junk folder with fake game inside should be skipped
        make_renpy_game(&root.join("backups").join("OldCopy"), "Old Copy");

        let cancel = Arc::new(AtomicBool::new(false));
        let mut streamed = 0usize;
        let summary = discover_batch_sources(
            &[root.to_path_buf()],
            &[],
            "scan-1",
            &cancel,
            |_| streamed += 1,
            |_| {},
        );

        assert!(!summary.cancelled);
        assert_eq!(summary.candidates.len(), 3);
        assert_eq!(streamed, 3);
        assert_eq!(summary.unsupported_archives.len(), 1);

        let titles: Vec<&str> = summary.candidates.iter().map(|c| c.title.as_str()).collect();
        assert!(titles.contains(&"Alpha Story"), "titles={titles:?}");
        assert!(titles.contains(&"Beta Quest"), "titles={titles:?}");
        assert!(summary.candidates.iter().any(|c| c.is_zip && c.engine == "renpy"));
        assert!(summary.candidates.iter().all(|c| c.selected_by_default));
    }

    #[test]
    fn a_game_is_offered_whole_and_not_its_www_folder() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("Paper Boat");
        make_rpgmaker_game(&game, "Paper Boat");
        fs::write(game.join("Game.exe"), "x").unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        let found = |root: &Path| {
            let found = discover_batch_sources(&[root.to_path_buf()], &[], "scan", &cancel, |_| {}, |_| {});
            found.candidates.into_iter().map(|c| PathBuf::from(c.source_path)).collect::<Vec<_>>()
        };
        assert_eq!(found(&game), [game.clone()]);
        assert_eq!(found(temp.path()), [game.clone()]);
        assert!(!is_multi_game_folder(&game));

        // In a folder that is no game itself, one called `www` is like any other.
        let site = temp.path().join("site/pages");
        make_renpy_game(&site.join("www"), "Quiet Orchard");
        fs::write(site.join("server.exe"), "x").unwrap();
        assert_eq!(found(&temp.path().join("site")), [site.join("www")]);
    }

    #[test]
    fn a_zip_with_a_password_is_marked_and_never_chosen() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Paper Boat.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        for name in ["Paper Boat/game/script.rpyc", "Paper Boat/renpy/common.rpy"] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
        let scan = || {
            let cancel = Arc::new(AtomicBool::new(false));
            discover_batch_sources(std::slice::from_ref(&path), &[], "scan", &cancel, |_| {}, |_| {}).candidates.remove(0)
        };
        let open = scan();
        assert_eq!((open.status.as_str(), open.selected_by_default), ("new", true));

        // Both the header of each file and the index say that it is encrypted.
        let mut bytes = fs::read(&path).unwrap();
        for i in 0..bytes.len() - 4 {
            match &bytes[i..i + 4] {
                b"PK\x03\x04" => bytes[i + 6] |= 1,
                b"PK\x01\x02" => bytes[i + 8] |= 1,
                _ => {}
            }
        }
        fs::write(&path, bytes).unwrap();
        let locked = scan();
        assert_eq!((locked.status.as_str(), locked.selected_by_default), ("locked", false));
        assert_eq!(locked.match_reason.as_deref(), Some(crate::scanner::LOCKED_ZIP));
        assert_eq!(locked.title, "Paper Boat");
    }

    #[test]
    fn a_game_that_a_title_has_the_saves_of_is_offered_to_it() {
        let temp = tempfile::tempdir().unwrap();
        let saves = temp.path().join("library/Paper Boat");
        std::fs::create_dir_all(saves.join("game/saves")).unwrap();
        for name in ["Paper Boat", "Paper Boat+"] {
            let game = temp.path().join("new").join(name).join("game");
            std::fs::create_dir_all(&game).unwrap();
            std::fs::write(game.join("script.rpy"), format!("define config.name = \"{name}\"")).unwrap();
        }
        let options = crate::GameFeatureOptions::default();
        let title = crate::new_game_from_import(&saves, Some("Paper Boat".into()), Some(Engine::RenPy), &options).unwrap();
        let title = Game { missing_build: true, ..title };
        let cancel = Arc::new(AtomicBool::new(false));
        let found = discover_batch_sources(&[temp.path().join("new")], std::slice::from_ref(&title), "scan", &cancel, |_| {}, |_| {});
        let mut joins: Vec<_> = found.candidates.into_iter().map(|c| (c.title, c.joins.map(|to| to.id))).collect();
        joins.sort();
        assert_eq!(joins, [("Paper Boat".into(), Some(title.id)), ("Paper Boat+".into(), None)]);
    }

    #[test]
    fn classifies_existing_updates_and_intra_batch_duplicates() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();

        let installed_dir = root.join("ExistingVN");
        make_renpy_game(&installed_dir, "Existing Novel");

        let updated_dir = root.join("UpdatedVN-2.0");
        fs::create_dir_all(updated_dir.join("game")).unwrap();
        fs::create_dir_all(updated_dir.join("renpy")).unwrap();
        fs::write(
            updated_dir.join("game").join("options.rpy"),
            "define config.name = _(\"Growing Novel\")\ndefine config.version = \"2.0\"\n",
        )
        .unwrap();

        // Two copies of the same new VN in the same batch
        make_renpy_game(&root.join("Twin-v1"), "Twin Tale");
        make_renpy_game(&root.join("Twin-v2"), "Twin Tale");

        let existing = vec![
            dummy_game("g1", "Existing Novel", &installed_dir, Some("1.0")),
            dummy_game("g2", "Growing Novel", &root.join("Elsewhere"), Some("1.0")),
        ];

        let cancel = Arc::new(AtomicBool::new(false));
        let summary = discover_batch_sources(
            &[root.to_path_buf()],
            &existing,
            "scan-2",
            &cancel,
            |_| {},
            |_| {},
        );

        let existing_cand = summary
            .candidates
            .iter()
            .find(|c| c.title == "Existing Novel")
            .unwrap();
        assert_eq!(existing_cand.status, "already_installed");
        assert!(!existing_cand.selected_by_default);

        let update_cand = summary
            .candidates
            .iter()
            .find(|c| c.title == "Growing Novel")
            .unwrap();
        assert_eq!(update_cand.status, "update");
        assert_eq!(update_cand.matched_game_id.as_deref(), Some("g2"));
        assert!(!update_cand.selected_by_default);

        let twins: Vec<_> = summary
            .candidates
            .iter()
            .filter(|c| c.title == "Twin Tale")
            .collect();
        assert_eq!(twins.len(), 2);
        assert!(twins.iter().all(|c| c.duplicate_in_batch));
        assert_eq!(twins.iter().filter(|c| c.selected_by_default).count(), 1);
    }

    #[test]
    fn cancellation_stops_scan_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        make_renpy_game(&tmp.path().join("One"), "One");

        let cancel = Arc::new(AtomicBool::new(true));
        let summary = discover_batch_sources(
            &[tmp.path().to_path_buf()],
            &[],
            "scan-cancel",
            &cancel,
            |_| {},
            |_| {},
        );
        assert!(summary.cancelled);
        assert!(summary.candidates.is_empty());
    }
}
