//! Extract human titles from installed visual novel folders.
use std::path::{Path, PathBuf};

use super::{humanize_title, is_generic_title};
use crate::cores::host::find_app_bundles;
use crate::engine::Engine;
use crate::game_files::{chosen, GameFiles};

/// Minimum priority for script/plist/readme titles (path humanization is lower).
const STRONG_TITLE_PRIO: i32 = 55;

/// Preferred: engine-core titles → macOS .app plist → folder humanization.
pub fn discover_title(game_path: &Path, engine: &Engine) -> (String, Vec<String>) {
    let candidates = collect_title_candidates(game_path, engine);
    let titles: Vec<String> = candidates.into_iter().map(|(_, t)| t).collect();
    let best = titles
        .first()
        .cloned()
        .unwrap_or_else(|| "Imported Game".into());
    (best, titles)
}

/// Title from scripts / plist / readme only — not path humanization.
pub fn discover_metadata_title(game_path: &Path, engine: &Engine) -> Option<String> {
    collect_title_candidates(game_path, engine)
        .into_iter()
        .find(|(prio, _)| *prio >= STRONG_TITLE_PRIO)
        .map(|(_, t)| t)
}

fn collect_title_candidates(game_path: &Path, engine: &Engine) -> Vec<(i32, String)> {
    let mut candidates: Vec<(i32, String)> = Vec::new();
    let files = GameFiles::title(game_path);

    // Engine-core-specific titles (Ren'Py config.name, etc.)
    for (prio, title) in crate::cores::get(engine.clone()).discover_titles(game_path) {
        push_unique(&mut candidates, prio, title);
    }

    // macOS app bundle display names
    for app in find_app_bundles(game_path) {
        if let Some(t) = plist_bundle_name(&files, &app) {
            push_unique(&mut candidates, 90, t);
        }
        if let Some(stem) = app.file_stem().and_then(|s| s.to_str()) {
            if !is_generic_title(stem) {
                push_unique(&mut candidates, 70, stem.to_string());
            }
        }
    }

    // README / Changes first-line heuristics
    for name in ["README.html", "README.md", "README.txt", "readme.txt", "Changes.txt"] {
        let p = game_path.join(name);
        if let Some(t) = title_from_readme(&files, &p) {
            push_unique(&mut candidates, 55, t);
        }
    }

    push_folder_names(&mut candidates, &Reader::now(), game_path);

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())));
    candidates
}

/// Adds folder names. A search on VNDB sends every candidate, so these must not tell who the reader is.
fn push_folder_names(candidates: &mut Vec<(i32, String)>, reader: &Reader, game_path: &Path) {
    let own = game_path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if !reader.owns(game_path) && !is_generic_title(own) && !is_build_name(own) {
        push_unique(candidates, 40, humanize_title(own));
    }
    // The folder around the game, only when nothing of the game itself gives a title.
    if candidates.is_empty() {
        if let Some(parent) = game_path.parent().filter(|parent| !reader.owns(parent) && !reader.shares(parent)) {
            let name = parent.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if !is_generic_title(name) && !is_build_name(name) {
                push_unique(candidates, 30, humanize_title(name));
            }
        }
    }
}

/// Whether a folder name only says which build is inside, such as `v1.2`, `1.0-pc` or `Release`.
pub(crate) fn is_build_name(name: &str) -> bool {
    // Enough on their own.
    const BUILD: &[&str] = &[
        "pc", "mac", "macos", "osx", "win", "win32", "win64", "windows", "linux", "x86", "x64", "amd64", "arm64", "64bit",
        "32bit", "release", "debug", "build", "builds", "dist", "www", "web", "html5",
    ];
    // Only beside one of those or a version, because each is also a title.
    const BESIDE: &[&str] =
        &["alpha", "beta", "final", "public", "universal", "all", "v", "ver", "version", "bit", "32", "64", "intel", "apple", "silicon"];
    let words = name.split(|c: char| c.is_whitespace() || "_-()[]{}+".contains(c)).filter(|word| !word.is_empty());
    let mut says_build = false;
    for word in words {
        let lower = word.to_ascii_lowercase();
        if BUILD.contains(&lower.as_str()) || check_version_token(word).is_some() {
            says_build = true;
        } else if !BESIDE.contains(&lower.as_str()) {
            return false;
        }
    }
    says_build
}

/// Who uses this computer, to keep the names of their folders to themselves.
struct Reader {
    home: Option<PathBuf>,
    /// Downloads, Documents and so on, where the system says they are. Linux translates their names.
    folders: Vec<PathBuf>,
    account: Vec<String>,
}

impl Reader {
    fn now() -> Self {
        use crate::sandbox::reader_folder;
        let home = reader_folder(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        let account = [home.as_deref().and_then(Path::file_name).map(PathBuf::from), reader_folder(if cfg!(windows) { "USERNAME" } else { "USER" })];
        Self {
            folders: [
                dirs::audio_dir(), dirs::desktop_dir(), dirs::document_dir(), dirs::download_dir(), dirs::picture_dir(),
                dirs::public_dir(), dirs::template_dir(), dirs::video_dir(),
            ]
            .into_iter()
            .flatten()
            .collect(),
            account: account.into_iter().flatten().map(|name| name.to_string_lossy().to_lowercase()).collect(),
            home,
        }
    }

    /// Whether a folder belongs to the reader or the system, and not to a game: a home folder, a disk,
    /// or one that holds many unrelated things. Its name is no title, and can be the reader's own name.
    fn owns(&self, folder: &Path) -> bool {
        const SHARED: &[&str] = &[
            "applications", "appdata", "cloudstorage", "common", "desktop", "documents", "downloads", "google drive", "home",
            "icloud drive", "library", "local", "movies", "music", "my documents", "my drive", "my games", "opt", "pictures",
            "program files", "program files (x86)", "programs", "public", "roaming", "shared", "shared drives", "steam",
            "steamapps", "temp", "templates", "tmp", "users", "videos", "visual novels", "volumes",
        ];
        let own = folder_name(Some(folder));
        // An `@` is likely part of an email address.
        if own.is_empty() || own.contains('@') || SHARED.contains(&own.as_str()) || self.account.contains(&own) {
            return true;
        }
        // `OneDrive - <company>`, `Dropbox (<team>)`, `GoogleDrive-<address>`
        if ["onedrive", "dropbox", "googledrive"].iter().any(|cloud| own.starts_with(cloud)) {
            return true;
        }
        let real = |path: &Path| chosen::real(path).ok();
        let same = |other: &PathBuf| other == folder || real(other).is_some_and(|other| Some(other) == real(folder));
        if self.home.iter().chain(&self.folders).any(same) {
            return true;
        }
        // Homes, also on another system's disk, accounts of cloud services, and the places where disks
        // appear. On Linux those of one user are in `/media/<user>` or `/run/media/<user>`.
        let around = folder.parent();
        let is = |path: Option<&Path>, places: &[&str]| path.is_some_and(|path| places.iter().any(|place| path == Path::new(place)));
        let media = ["/media", "/run/media"];
        matches!(folder_name(around).as_str(), "users" | "home" | "cloudstorage")
            || is(around, &["/Volumes", "/mnt"])
            || is(around, &media)
            || is(around.and_then(Path::parent), &media)
    }

    /// Whether a folder in a team's cloud storage can be named after the team or one of its people.
    fn shares(&self, folder: &Path) -> bool {
        let around = folder_name(folder.parent());
        around == "shared drives" || around.starts_with("onedrive-") || (around.starts_with("dropbox") && around != "dropbox")
    }
}

fn folder_name(path: Option<&Path>) -> String {
    path.and_then(Path::file_name).map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn push_unique(out: &mut Vec<(i32, String)>, prio: i32, title: String) {
    let cleaned = clean_title_value(&title);
    if cleaned.is_empty() || cleaned.len() < 2 {
        return;
    }
    if is_generic_title(&cleaned) {
        return;
    }
    let key = normalize_key(&cleaned);
    if out.iter().any(|(_, t)| normalize_key(t) == key) {
        if let Some(existing) = out.iter_mut().find(|(_, t)| normalize_key(t) == key) {
            if prio > existing.0 {
                *existing = (prio, cleaned);
            }
        }
        return;
    }
    out.push((prio, cleaned));
}

/// Control characters, and the ones that turn the direction of the text after them.
fn hides_or_turns_text(c: char) -> bool {
    (c.is_control() && !c.is_whitespace())
        || matches!(c, '\u{61c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

pub(crate) fn clean_title_value(s: &str) -> String {
    let s = s.replace(hides_or_turns_text, "");
    let s = s
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '“' || c == '”')
        .trim();
    let mut out = String::new();
    let mut prev_space = false;
    for c in s.chars() {
        if c.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(c);
            prev_space = false;
        }
    }
    out.trim().to_string()
}

pub fn normalize_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn plist_bundle_name(files: &GameFiles, app: &Path) -> Option<String> {
    let plist = app.join("Contents").join("Info.plist");
    let text = files.read_to_string(&plist).ok()?;
    for key in ["CFBundleDisplayName", "CFBundleName"] {
        if let Some(v) = plist_string_value(&text, key) {
            let v = clean_title_value(&v);
            if !v.is_empty() && !is_generic_title(&v) {
                return Some(v);
            }
        }
    }
    None
}

fn plist_string_value(xml: &str, key: &str) -> Option<String> {
    let marker = format!("<key>{}</key>", key);
    let idx = xml.find(&marker)?;
    let rest = &xml[idx + marker.len()..];
    let s_marker = "<string>";
    let s_idx = rest.find(s_marker)?;
    let between = &rest[..s_idx];
    if between.contains("<key>") {
        return None;
    }
    let start = s_idx + s_marker.len();
    let end = rest[start..].find("</string>")?;
    Some(rest[start..start + end].to_string())
}

fn title_from_readme(files: &GameFiles, path: &Path) -> Option<String> {
    let text = String::from_utf8(files.read_small(path)?).ok()?;
    let is_html = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm"))
        .unwrap_or(false);
    title_from_readme_text(&text, is_html)
}

fn title_from_readme_text(text: &str, is_html: bool) -> Option<String> {
    if is_html {
        if let Some(t) = between(text, "<title>", "</title>")
            .or_else(|| between(text, "<h1>", "</h1>"))
            .or_else(|| between(text, "<h1 ", "</h1>").and_then(|_| between(text, ">", "</h1>")))
        {
            let cleaned = clean_title_value(&strip_tags(t));
            if cleaned.len() >= 3 {
                return Some(cleaned);
            }
        }
    }
    for line in text.lines().take(20) {
        let line = clean_title_value(line);
        if line.len() < 3 || line.len() > 80 {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("http") || lower.starts_with("version") || lower.starts_with("===") {
            continue;
        }
        if line.chars().any(|c| c.is_alphabetic()) {
            return Some(line);
        }
    }
    None
}

/// Inspect a `.zip` archive in-place (without extracting) to discover the real game title,
/// candidate query titles, and version from scripts, plists, engine metadata, launchers,
/// top-level folders, and finally the archive stem.
pub fn discover_title_and_version_zip(zip_path: &Path) -> (String, Vec<String>, Option<String>) {
    titles_and_version_in_zip(zip_path, &Reader::now())
}

fn titles_and_version_in_zip(zip_path: &Path, reader: &Reader) -> (String, Vec<String>, Option<String>) {
    use std::collections::HashSet;
    use std::io::Read;

    let mut candidates: Vec<(i32, String)> = Vec::new();
    let mut script_version: Option<String> = None;
    let mut plist_version: Option<String> = None;
    let mut folder_version: Option<String> = None;

    let stem = zip_path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Imported Game".into());
    let stem_version = extract_version_from_name(&stem);
    let stem_human = humanize_title(&stem);
    if !stem_human.is_empty() {
        push_unique(&mut candidates, 40, stem_human.clone());
    }

    const MAX_READ_BYTES: u64 = 256 * 1024;

    if let Ok(file) = chosen::open(zip_path) {
        if let Ok(mut archive) = zip::ZipArchive::new(file) {
            let mut top_dirs: HashSet<String> = HashSet::new();
            let mut metadata_indices: Vec<(usize, &'static str)> = Vec::new();
            let count = archive.len();
            let ini_files = crate::cores::placeholder::INI_FILES.map(str::to_ascii_lowercase);

            for i in 0..count {
                let Ok(entry) = archive.by_index_raw(i) else {
                    continue;
                };
                let Ok(name) = entry.name() else {
                    continue;
                };
                let raw_name = name.replace('\\', "/");
                let trimmed = raw_name.trim_start_matches("./").trim_start_matches('/');
                if trimmed.is_empty()
                    || trimmed.starts_with("__MACOSX/")
                    || trimmed.contains("/__MACOSX/")
                {
                    continue;
                }

                let parts: Vec<&str> = trimmed.split('/').filter(|s| !s.is_empty()).collect();
                if parts.is_empty() {
                    continue;
                }

                if parts.len() > 1 || raw_name.ends_with('/') {
                    top_dirs.insert(parts[0].to_string());
                }

                // .app bundle name anywhere in the first 3 path levels
                for seg in parts.iter().take(3) {
                    if let Some(app_stem) = seg
                        .strip_suffix(".app")
                        .or_else(|| seg.strip_suffix(".APP"))
                    {
                        if !is_generic_title(app_stem) {
                            push_unique(&mut candidates, 70, humanize_title(app_stem));
                        }
                    }
                }

                let lower = trimmed.to_ascii_lowercase();
                let file_name_lower = parts.last().copied().unwrap_or("").to_ascii_lowercase();

                // Top-level (or inside single wrapper dir) executable stems
                if parts.len() <= 2 && !raw_name.ends_with('/') {
                    if let Some(exe_stem) = parts
                        .last()
                        .and_then(|f| {
                            f.strip_suffix(".exe")
                                .or_else(|| f.strip_suffix(".EXE"))
                                .or_else(|| f.strip_suffix(".sh"))
                                .or_else(|| f.strip_suffix(".SH"))
                        })
                    {
                        if !is_generic_launcher_stem(exe_stem) {
                            push_unique(&mut candidates, 60, humanize_title(exe_stem));
                            if folder_version.is_none() {
                                folder_version = extract_version_from_name(exe_stem);
                            }
                        }
                    }
                }

                if entry.size() > MAX_READ_BYTES * 4 {
                    continue;
                }

                if matches!(
                    file_name_lower.as_str(),
                    "options.rpy" | "gui.rpy" | "00options.rpy" | "script.rpy"
                ) {
                    metadata_indices.push((i, "renpy_rpy"));
                } else if matches!(
                    file_name_lower.as_str(),
                    "options.rpyc" | "gui.rpyc" | "00options.rpyc"
                ) {
                    metadata_indices.push((i, "renpy_rpyc"));
                } else if lower.ends_with(".app/contents/info.plist") {
                    metadata_indices.push((i, "info_plist"));
                } else if lower.ends_with("/data/system.json") || lower == "data/system.json" {
                    metadata_indices.push((i, "rpgmaker_system"));
                } else if parts.len() <= 2 && ini_files.contains(&file_name_lower) {
                    metadata_indices.push((i, "rpgmaker_ini"));
                } else if file_name_lower == "project.godot" && parts.len() <= 3 {
                    metadata_indices.push((i, "godot_project"));
                } else if parts.len() <= 2
                    && matches!(
                        file_name_lower.as_str(),
                        "readme.html" | "readme.md" | "readme.txt" | "changes.txt"
                    )
                {
                    metadata_indices.push((i, "readme"));
                }
            }

            if top_dirs.len() == 1 {
                if let Some(dir_name) = top_dirs.into_iter().next() {
                    if !is_generic_title(&dir_name) && !reader.owns(Path::new(&dir_name)) {
                        push_unique(&mut candidates, 50, humanize_title(&dir_name));
                    }
                    if folder_version.is_none() {
                        folder_version = extract_version_from_name(&dir_name);
                    }
                }
            }

            for (idx, kind) in metadata_indices.into_iter().take(24) {
                let Ok(entry) = archive.by_index(idx) else {
                    continue;
                };
                let is_html = entry
                    .name()
                    .map(|n| n.to_ascii_lowercase().ends_with(".html"))
                    .unwrap_or(false);
                let mut buf = Vec::new();
                if entry.take(MAX_READ_BYTES).read_to_end(&mut buf).is_err() {
                    continue;
                }
                match kind {
                    "renpy_rpy" => {
                        let text = String::from_utf8_lossy(&buf);
                        for t in crate::cores::renpy::title::parse_config_name(&text) {
                            push_unique(&mut candidates, 100, t);
                        }
                        if script_version.is_none() {
                            script_version =
                                crate::cores::renpy::title::parse_config_version(&text);
                        }
                    }
                    "renpy_rpyc" => {
                        if let Some(t) = crate::cores::renpy::title::parse_rpyc_config_name(&buf) {
                            push_unique(&mut candidates, 95, t);
                        }
                        if script_version.is_none() {
                            script_version =
                                crate::cores::renpy::title::parse_rpyc_config_version(&buf);
                        }
                    }
                    "info_plist" => {
                        let text = String::from_utf8_lossy(&buf);
                        for key in ["CFBundleDisplayName", "CFBundleName"] {
                            if let Some(v) = plist_string_value(&text, key) {
                                push_unique(&mut candidates, 90, v);
                            }
                        }
                        if plist_version.is_none() {
                            for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
                                if let Some(v) = plist_string_value(&text, key) {
                                    let v = v.trim();
                                    if !v.is_empty() && v != "1.0" && v != "0.1" {
                                        plist_version = Some(v.to_string());
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    "rpgmaker_system" => {
                        if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&buf) {
                            if let Some(t) = val.get("gameTitle").and_then(|v| v.as_str()) {
                                push_unique(&mut candidates, 95, t.to_string());
                            }
                        }
                    }
                    "rpgmaker_ini" => {
                        if let Some(t) = crate::cores::placeholder::ini_title(&buf) {
                            push_unique(&mut candidates, 95, t);
                        }
                    }
                    "godot_project" => {
                        let text = String::from_utf8_lossy(&buf);
                        for line in text.lines() {
                            let line = line.trim();
                            if let Some(rest) = line.strip_prefix("config/name=") {
                                let val = clean_title_value(rest);
                                if !val.is_empty() {
                                    push_unique(&mut candidates, 95, val);
                                }
                            }
                        }
                    }
                    "readme" => {
                        let text = String::from_utf8_lossy(&buf);
                        if let Some(t) = title_from_readme_text(&text, is_html) {
                            push_unique(&mut candidates, 55, t);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.len().cmp(&b.1.len())));
    let titles: Vec<String> = candidates.into_iter().map(|(_, t)| t).collect();
    let best = titles
        .first()
        .cloned()
        .or_else(|| (!stem_human.is_empty()).then_some(stem_human))
        .unwrap_or_else(|| "Imported Game".into());

    let preferred_folder_ver = folder_version.or(stem_version);
    let version = match script_version {
        Some(sv) if (sv == "1.0" || sv == "0.1") && preferred_folder_ver.is_some() => {
            preferred_folder_ver
        }
        Some(sv) => Some(sv),
        None => preferred_folder_ver.or(plist_version),
    };

    (best, titles, version)
}

fn is_generic_launcher_stem(stem: &str) -> bool {
    let lower = stem.trim().to_ascii_lowercase();
    if is_generic_title(&lower) {
        return true;
    }
    matches!(
        lower.as_str(),
        "unitycrashhandler64"
            | "unitycrashhandler32"
            | "python"
            | "pythonw"
            | "renpy"
            | "nw"
            | "game"
            | "start"
            | "launch"
            | "play"
            | "run"
            | "unins000"
            | "setup"
    )
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> Option<&'a str> {
    let start = s.to_ascii_lowercase().find(&a.to_ascii_lowercase())?;
    let rest = &s[start + a.len()..];
    let end = rest.to_ascii_lowercase().find(&b.to_ascii_lowercase())?;
    Some(&rest[..end])
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in s.chars() {
        if c == '<' {
            in_tag = true;
            continue;
        }
        if c == '>' {
            in_tag = false;
            continue;
        }
        if !in_tag {
            out.push(c);
        }
    }
    out
}

fn plist_bundle_version(files: &GameFiles, app: &Path) -> Option<String> {
    let plist = app.join("Contents").join("Info.plist");
    let text = files.read_to_string(&plist).ok()?;
    for key in ["CFBundleShortVersionString", "CFBundleVersion"] {
        if let Some(v) = plist_string_value(&text, key) {
            let v = v.trim();
            if !v.is_empty() {
                return Some(v.to_string());
            }
        }
    }
    None
}

/// Discover version: checks engine core first, then folder/parent name, .app plists, and executables.
pub fn discover_version(game_path: &Path, engine: &Engine) -> Option<String> {
    let folder_ver = game_path
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(extract_version_from_name);

    if let Some(core_ver) = crate::cores::get(engine.clone()).discover_version(game_path) {
        // If core returned template boilerplate like "1.0" or "0.1", but folder has a specific release version, prefer folder.
        if (core_ver == "1.0" || core_ver == "0.1") && folder_ver.is_some() {
            if let Some(ref fv) = folder_ver {
                if fv != &core_ver {
                    return Some(fv.clone());
                }
            }
        }
        return Some(core_ver);
    }

    if let Some(fv) = folder_ver {
        return Some(fv);
    }

    // Check app bundle plist on macOS
    for app in find_app_bundles(game_path) {
        if let Some(v) = plist_bundle_version(&GameFiles::title(game_path), &app) {
            if v != "1.0" && v != "0.1" {
                return Some(v);
            }
        }
    }

    // Check executable names (e.g. GameName-4.9.exe)
    if let Some(v) = version_from_executables(game_path) {
        return Some(v);
    }

    // Check parent folder name (e.g. /Games/GameName-4.9-pc/GameName)
    if let Some(parent) = game_path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
        if let Some(v) = extract_version_from_name(parent) {
            return Some(v);
        }
    }

    None
}

fn version_from_executables(game_path: &Path) -> Option<String> {
    for item in GameFiles::title(game_path).items(game_path) {
        let p = item.path();
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("");
        if ext.eq_ignore_ascii_case("exe")
            || ext.eq_ignore_ascii_case("app")
            || ext.eq_ignore_ascii_case("sh")
        {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                if let Some(v) = extract_version_from_name(stem) {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Extracts a version string from a filename, folder name, or archive stem.
/// Handles common patterns like:
/// - "Game-0.4.9-pc" -> "0.4.9"
/// - "HarborLights-v0.2.1-mac" -> "0.2.1"
/// - "StarryNights-0.8.2-win" -> "0.8.2"
/// - "Game [v4.9]" -> "4.9"
/// - "Game (4.9)" -> "4.9"
/// - "Game 4.9" -> "4.9"
/// - "Game v4.9" -> "4.9"
/// - "[Dev] Game v4.9 [Win]" -> "4.9"
/// - "Game-4.9.exe" -> "4.9"
pub fn extract_version_from_name(name: &str) -> Option<String> {
    let mut clean = name.trim();
    for ext in [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".zip", ".rar", ".7z",
        ".exe", ".app", ".sh", ".dmg", ".apk",
    ] {
        if let Some(stripped) = clean.strip_suffix(ext) {
            clean = stripped;
            break;
        }
    }

    let parts: Vec<&str> = clean
        .split(|c: char| c.is_whitespace() || c == '_' || c == '-' || c == '[' || c == ']' || c == '(' || c == ')' || c == '{' || c == '}')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();

    let mut candidates = Vec::new();
    for token in parts.iter().rev() {
        if let Some(ver) = check_version_token(token) {
            candidates.push(ver);
        }
    }

    if let Some(multi) = candidates.iter().find(|c| c.contains('.')) {
        return Some(multi.clone());
    }
    candidates.into_iter().next()
}

fn check_version_token(token: &str) -> Option<String> {
    let t = token.trim();
    if t.is_empty() {
        return None;
    }
    let lower = t.to_ascii_lowercase();

    let noise = [
        "pc", "mac", "win", "windows", "osx", "linux", "universal", "all",
        "x86", "x64", "x86_64", "arm64", "64bit", "32bit", "final", "public",
        "patreon", "steam", "itch", "release", "beta", "alpha", "demo",
        "trial", "sample", "prologue", "preview", "build", "v", "ver", "version",
    ];
    if noise.contains(&lower.as_str()) {
        return None;
    }

    let mut core = lower.as_str();
    for plat in ["pc", "mac", "win", "windows", "osx", "linux", "all", "universal", "x64", "x86"] {
        if core.len() > plat.len() + 1 && core.ends_with(plat) {
            core = &core[..core.len() - plat.len()];
            core = core.trim_end_matches(['-', '_', '.']);
            break;
        }
    }

    let had_v_prefix = core.starts_with('v') || core.starts_with("ver");
    let after_v = core
        .strip_prefix("version")
        .or_else(|| core.strip_prefix("ver"))
        .or_else(|| core.strip_prefix('v'))
        .unwrap_or(core)
        .trim_start_matches(['-', '_', '.']);

    if after_v.is_empty() {
        return None;
    }

    let first_char = after_v.chars().next()?;
    if !first_char.is_ascii_digit() {
        return None;
    }

    // Reject resolution labels like "1080p", "720p"
    if after_v.ends_with('p')
        && (after_v.starts_with("1080")
            || after_v.starts_with("720")
            || after_v.starts_with("480")
            || after_v.starts_with("2160"))
    {
        return None;
    }

    let segments: Vec<&str> = after_v.split('.').collect();
    if segments.len() >= 2 && segments.len() <= 5 {
        let first_seg = segments[0];
        let Ok(first_num) = first_seg.parse::<u64>() else {
            return None;
        };

        if !had_v_prefix && (1990..=2099).contains(&first_num) && segments.len() == 2 {
            return None;
        }

        for seg in &segments[1..segments.len() - 1] {
            if !seg.chars().all(|c| c.is_ascii_digit()) || seg.is_empty() {
                return None;
            }
        }

        let last_seg = segments.last()?;
        if last_seg.is_empty() {
            return None;
        }
        let numeric_prefix: String = last_seg.chars().take_while(|c| c.is_ascii_digit()).collect();
        if numeric_prefix.is_empty() {
            return None;
        }

        return Some(after_v.to_string());
    } else if segments.len() == 1 && had_v_prefix {
        let numeric_prefix: String = after_v.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !numeric_prefix.is_empty() {
            return Some(after_v.to_string());
        }
    }

    None
}

/// Parse a title to determine if it is a Demo, Trial, Prologue, or Sample release,
/// returning the cleaned base title and a boolean indicating demo status.
pub fn parse_title_demo_status(title: &str) -> (String, bool) {
    // Only ASCII, so that a place in one is the same place in the other.
    let lower = title.to_ascii_lowercase();
    let demo_patterns = [
        " (demo)", " [demo]", " - demo", " _demo", " demo",
        " (trial edition)", " [trial edition]", " - trial edition", " trial edition",
        " (trial version)", " [trial version]", " - trial version", " trial version",
        " (trial)", " [trial]", " - trial", " _trial", " trial",
        " (prologue)", " [prologue]", " - prologue", " prologue",
        " (sample)", " [sample]", " - sample", " sample",
        " (preview)", " [preview]", " - preview", " preview",
        " (teaser)", " [teaser]", " - teaser", " teaser",
        " (taikenban)", " [taikenban]", " taikenban",
        " (体験版)", " [体験版]", " 体験版", "体験版",
        " trial版", " (trial版)",
    ];

    for pat in demo_patterns {
        if let Some(idx) = lower.rfind(pat) {
            let base = title[..idx].trim_end_matches(|c: char| c == '-' || c == '_' || c == ':' || c.is_whitespace());
            if !base.is_empty() {
                return (clean_title_value(base), true);
            }
        }
    }

    (title.trim().to_string(), false)
}

/// Normalized alphanumeric key of the base title (demo tags stripped).
pub fn clean_base_key(title: &str) -> String {
    let (base, _) = parse_title_demo_status(title);
    normalize_key(&base)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_demo_and_trial_titles() {
        // Letters whose small form is longer or shorter.
        assert_eq!(parse_title_demo_status("İİ体験版"), ("İİ".to_string(), true));
        assert_eq!(parse_title_demo_status("İİİ Demo"), ("İİİ".to_string(), true));

        let (base, is_demo) = parse_title_demo_status("Wake the Sleeper Demo");
        assert!(is_demo);
        assert_eq!(base, "Wake the Sleeper");

        let (base, is_demo) = parse_title_demo_status("Moonwell - Trial Edition");
        assert!(is_demo);
        assert_eq!(base, "Moonwell");

        let (base, is_demo) = parse_title_demo_status("Salt/pepper soup [Trial]");
        assert!(is_demo);
        assert_eq!(base, "Salt/pepper soup");

        let (base, is_demo) = parse_title_demo_status("Keeper of the Quiet Night (Prologue)");
        assert!(is_demo);
        assert_eq!(base, "Keeper of the Quiet Night");

        let (base, is_demo) = parse_title_demo_status("Paper Umbrella 体験版");
        assert!(is_demo);
        assert_eq!(base, "Paper Umbrella");

        let (base, is_demo) = parse_title_demo_status("Kettle;Teapot 0");
        assert!(!is_demo);
        assert_eq!(base, "Kettle;Teapot 0");

        assert_eq!(clean_base_key("Wake the Sleeper Demo"), clean_base_key("Wake the Sleeper"));
    }

    /// What a search on VNDB would send for a game in this folder.
    fn sent(folder: &Path) -> Vec<String> {
        fs::create_dir_all(folder).unwrap();
        discover_title(folder, &Engine::Other).1
    }

    #[test]
    fn the_folder_around_a_game_is_not_sent_while_the_game_has_a_name() {
        let tmp = tempfile::tempdir().unwrap();
        let shelf = tmp.path().join("Private shelf");
        assert_eq!(sent(&shelf.join("Paper Boat")), ["Paper Boat"]);
        // Its own folder says nothing, but its files do.
        fs::create_dir_all(shelf.join("game")).unwrap();
        fs::write(shelf.join("game/README.txt"), "Paper Kite").unwrap();
        assert_eq!(sent(&shelf.join("game")), ["Paper Kite"]);
        // Nothing else to go by.
        assert_eq!(sent(&tmp.path().join("Paper Moon/game")), ["Paper Moon"]);
    }

    #[test]
    fn a_folder_that_names_a_build_leaves_the_title_to_the_folder_around_it() {
        let tmp = tempfile::tempdir().unwrap();
        for build in ["v1.2", "1.0-pc", "Windows x64", "Release", "www", "win-64-bit", "V2", "0.9 (beta)", "game"] {
            assert_eq!(sent(&tmp.path().join("Paper Boat").join(build)), ["Paper Boat"], "{build}");
            // Two such folders say nothing together.
            assert_eq!(sent(&tmp.path().join("v3.0").join(build)), Vec::<String>::new(), "{build}");
        }
        // Titles that only look a little like one.
        for title in ["Alpha", "Final", "1999", "Web of Paper", "Windows to the Sea", "Paper Boat 2"] {
            assert_eq!(sent(&tmp.path().join("Private shelf").join(title)), [title]);
        }
    }

    #[test]
    fn a_home_folder_is_never_sent() {
        let home = crate::sandbox::reader_folder(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
        assert_eq!(sent(&home.join("Paper Boat")), ["Paper Boat"]);
        // Directly in it, in a shared folder of it, or the home folder itself.
        for folder in [home.join("game"), home.join("Downloads/v1.2"), home.join("Downloads"), home.clone()] {
            assert_eq!(sent(&folder), Vec::<String>::new(), "{}", folder.display());
        }
    }

    #[test]
    fn a_folder_named_after_the_account_is_never_sent() {
        let reader = robin("/data/people/robin", &[]);
        let titles = |folder: &str| {
            let mut titles = Vec::new();
            push_folder_names(&mut titles, &reader, Path::new(folder));
            titles.into_iter().map(|(_, title)| title).collect::<Vec<_>>()
        };
        for folder in ["/games/robin", "/games/Robin", "/games/robin/game", "/games/robin/v1.2"] {
            assert_eq!(titles(folder), Vec::<String>::new(), "{folder}");
        }
        // Another name is a title, as far as VNCove can tell.
        assert_eq!(titles("/games/wren/game"), titles("/games/wren"));
        assert_eq!(titles("/games/wren").len(), 1);
    }

    #[test]
    fn the_folder_in_a_zip_is_not_sent_when_it_names_the_reader() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("Paper Boat.zip");
        for (folder, titles) in [("robin", 1), ("Robin", 1), ("kim@example.com", 1), ("OneDrive - Paper Team", 1), ("Paper Kite", 2)] {
            let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
            zip.start_file(format!("{folder}/story.dat"), zip::write::SimpleFileOptions::default()).unwrap();
            zip.finish().unwrap();
            let (_, sent, _) = titles_and_version_in_zip(&path, &robin("/data/people/robin", &[]));
            assert_eq!(sent.len(), titles, "{sent:?}");
            assert!(sent.contains(&"Paper Boat".to_string()));
        }
    }

    #[test]
    fn no_engine_offers_the_name_of_the_folder_itself() {
        for engine in [Engine::RenPy, Engine::Unity, Engine::Godot, Engine::RpgMaker, Engine::Other] {
            let tmp = tempfile::tempdir().unwrap();
            for (folder, titles) in [
                ("kim@example.com", vec![]), ("OneDrive - Paper Team", vec![]), ("Downloads", vec![]),
                ("Paper Boat/v1.2", vec!["Paper Boat"]), ("Private shelf/Paper Kite", vec!["Paper Kite"]),
            ] {
                let folder = tmp.path().join(folder);
                fs::create_dir_all(&folder).unwrap();
                assert!(crate::cores::get(engine.clone()).discover_titles(&folder).is_empty());
                assert_eq!(discover_title(&folder, &engine).1, titles, "{engine:?}");
            }
        }
    }

    fn robin(home: &str, folders: &[&str]) -> Reader {
        Reader { home: Some(home.into()), folders: folders.iter().map(PathBuf::from).collect(), account: vec!["robin".into()] }
    }

    #[test]
    #[cfg(unix)]
    fn folders_of_the_reader_and_the_system_give_no_title() {
        // What the system names, in the reader's language.
        let linux = robin("/data/people/robin", &["/data/people/robin/Téléchargements", "/data/people/robin/Descargas"]);
        for folder in [
            "/data/people/robin", "/data/people/robin/Téléchargements", "/data/people/robin/Descargas", "/home/kim",
            "/mnt/windows/Users/kim", "/media/kim", "/media/kim/Kim’s disk", "/run/media/kim", "/run/media/kim/USB", "/mnt/usb",
            "/games/Robin", "/", "/x/Downloads", "/x/desktop",
        ] {
            assert!(linux.owns(Path::new(folder)), "{folder}");
        }
        let mac = robin("/Users/robin", &["/Users/robin/Downloads"]);
        for folder in [
            "/Users/robin", "/Users/kim", "/Users", "/Volumes/Kim’s disk", "/Users/robin/Library/CloudStorage",
            "/Users/robin/Library/CloudStorage/GoogleDrive-robin@example.com", "/Users/robin/Library/CloudStorage/Box-Paper Team",
            "/Users/robin/Library/CloudStorage/GoogleDrive-robin@example.com/My Drive", "/Users/robin/Dropbox (Paper Team)",
            "/Users/robin/OneDrive - Paper Team", "/x/from kim@example.com",
        ] {
            assert!(mac.owns(Path::new(folder)), "{folder}");
        }
        for folder in ["/x/Dropbox (Paper Team)/Kim Example", "/x/Shared drives/Paper Team", "/x/OneDrive-SharedLibraries-Paper/Team"] {
            assert!(mac.shares(Path::new(folder)), "{folder}");
        }
        for folder in ["/data/people/robin/Paper Boat", "/Volumes/Disk/Paper Boat", "/media/kim/USB/Paper Boat", "/x/Dropbox/Paper Boat"] {
            assert!(!linux.owns(Path::new(folder)) && !linux.shares(Path::new(folder)), "{folder}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn folders_of_the_reader_and_the_system_give_no_title() {
        let reader = robin(r"C:\Users\robin", &[r"D:\Meine Downloads"]);
        for folder in [
            r"C:\Users\Robin", r"C:\Users\kim", r"C:\Users", r"D:\", r"D:\Meine Downloads", r"D:\Downloads", r"E:\Robin",
            r"C:\Program Files (x86)", r"C:\Users\robin\OneDrive - Paper Team", r"C:\Users\robin\Dropbox (Paper Team)",
            r"G:\My Drive", r"D:\kim@example.com",
        ] {
            assert!(reader.owns(Path::new(folder)), "{folder}");
        }
        for folder in [r"C:\Users\robin\Paper Boat", r"D:\Paper Boat", r"D:\Games\Paper Boat"] {
            assert!(!reader.owns(Path::new(folder)) && !reader.shares(Path::new(folder)), "{folder}");
        }
    }

    #[test]
    fn discovers_plist_title() {
        let tmp = std::env::temp_dir().join(format!("vn_title_plist_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let app = tmp.join("Game.app");
        let contents = app.join("Contents");
        fs::create_dir_all(&contents).unwrap();
        let mut f = fs::File::create(contents.join("Info.plist")).unwrap();
        write!(
            f,
            r#"<?xml version="1.0"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleDisplayName</key>
<string>Afterschool Astronomy</string>
</dict></plist>"#
        )
        .unwrap();

        let (best, all) = discover_title(&tmp, &Engine::RenPy);
        assert_eq!(best, "Afterschool Astronomy");
        assert!(all.iter().any(|t| t == "Afterschool Astronomy"));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn extracts_versions_from_names_accurately() {
        assert_eq!(extract_version_from_name("Overmorrow-0.4.9-pc"), Some("0.4.9".into()));
        assert_eq!(extract_version_from_name("HarborLights-v0.2.1-mac"), Some("0.2.1".into()));
        assert_eq!(extract_version_from_name("StarryNights-0.8.2-win"), Some("0.8.2".into()));
        assert_eq!(extract_version_from_name("GameName [v4.9]"), Some("4.9".into()));
        assert_eq!(extract_version_from_name("GameName (4.9)"), Some("4.9".into()));
        assert_eq!(extract_version_from_name("GameName 4.9"), Some("4.9".into()));
        assert_eq!(extract_version_from_name("GameName v4.9"), Some("4.9".into()));
        assert_eq!(extract_version_from_name("[Dev] GameName v4.9 [Win]"), Some("4.9".into()));
        assert_eq!(extract_version_from_name("Game-4.9.exe"), Some("4.9".into()));
        assert_eq!(extract_version_from_name("Game-v1"), Some("1".into()));
        assert_eq!(extract_version_from_name("Game 1.0.2a"), Some("1.0.2a".into()));

        // Non-versions must be rejected
        assert_eq!(extract_version_from_name("Game 2"), None);
        assert_eq!(extract_version_from_name("Game-1080p"), None);
        assert_eq!(extract_version_from_name("Game-pc"), None);
        assert_eq!(extract_version_from_name("Game-2024"), None);
    }

    #[test]
    fn display_title_and_script_version_win_over_build_identifiers() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("Orchard-v13.zip");
        let mut writer = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        writer.start_file("Orchard/game/script.rpy", zip::write::SimpleFileOptions::default()).unwrap();
        writer.write_all(br#"define config.name = _("Ren'Py Tutorial Game")
define build.name = "tutorial_7"
define config.version = "1.3"
"#).unwrap();
        writer.finish().unwrap();
        let (title, _, version) = discover_title_and_version_zip(&zip_path);
        assert_eq!(title, "Ren'Py Tutorial Game");
        assert_eq!(version.as_deref(), Some("1.3"));
    }

    #[test]
    fn discovers_title_and_version_inside_renpy_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("download_99123.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer
                .start_file("MyVN-0.4.2-pc/game/options.rpy", opts)
                .unwrap();
            writer
                .write_all(
                    b"define config.name = _(\"Lantern Street\")\ndefine config.version = \"0.4.2\"\n",
                )
                .unwrap();
            writer.finish().unwrap();
        }

        let (best, queries, version) = discover_title_and_version_zip(&zip_path);
        assert_eq!(best, "Lantern Street");
        assert!(queries.iter().any(|q| q == "Lantern Street"));
        assert_eq!(version, Some("0.4.2".into()));
    }

    #[test]
    fn an_older_rpg_maker_zip_is_named_by_its_ini() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("release_pack.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("build/Game.ini", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"[Game]\r\nTitle=Paper Boat\r\n").unwrap();
        zip.finish().unwrap();
        assert_eq!(discover_title_and_version_zip(&path).0, "Paper Boat");

        // One deeper belongs to something the game only comes with.
        let path = tmp.path().join("release_pack_2.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("Quiet Orchard/tools/Game.ini", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"[Game]\r\nTitle=Paper Boat\r\n").unwrap();
        zip.finish().unwrap();
        assert_eq!(discover_title_and_version_zip(&path).0, "Quiet Orchard");
    }

    #[test]
    fn a_title_has_no_characters_that_hide_or_turn_text() {
        assert_eq!(clean_title_value("\u{202e}\"Paper\u{7} \t\u{2066}Boat\u{2069}\"\0"), "Paper Boat");
        assert_eq!(clean_title_value("\u{200f}\u{61c}קיץ é 紙の舟"), "קיץ é 紙の舟");
    }

    #[test]
    fn discovers_title_inside_rpgmaker_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("release_pack.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let opts = zip::write::SimpleFileOptions::default();
            writer.start_file("Game/www/data/System.json", opts).unwrap();
            writer
                .write_all(br#"{"gameTitle": "Lanterns at Dusk"}"#)
                .unwrap();
            writer.finish().unwrap();
        }

        let (best, _, _) = discover_title_and_version_zip(&zip_path);
        assert_eq!(best, "Lanterns at Dusk");
    }
}
