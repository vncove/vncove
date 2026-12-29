use std::path::{Path, PathBuf, Component};
use serde::Serialize;
use zip::ZipArchive;
use std::fs;
use std::io::{self, Read};
use crate::engine::Engine;
use crate::game_files::GameFiles;

pub mod batch;
pub mod title_extract;

/// Result of extracting a zip into the library.
#[derive(Debug, Clone)]
pub struct ImportResult {
    pub game_root: PathBuf,
    /// Prefer this over raw folder names like "autorun".
    pub title: String,
    pub engine: Engine,
}

/// Progress payload emitted during zip import.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportProgress {
    pub stage: String,
    pub current: u64,
    pub total: u64,
    pub message: String,
}

pub fn detect_engine(game_path: &Path) -> Engine {
    crate::cores::detect_engine(game_path)
}

/// Folders/files that are CD installers, junk, or never the game root.
pub(crate) fn is_junk_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "__macosx"
            | ".ds_store"
            | "thumbs.db"
            | ".git"
            | ".svn"
            | "autorun"
            | "autoplay"
            | "setup"
            | "installer"
            | "install"
            | "support"
            | "redist"
            | "directx"
            | "vcredist"
            | "$recycle.bin"
            | "system volume information"
            | "crack"
            | "codec"
            | "update"
    ) || n.starts_with('.')
}

/// Folder names that make bad display titles even if used as root.
pub(crate) fn is_generic_title(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    is_junk_name(name)
        || matches!(
            n.as_str(),
            "game"
                | "games"
                | "data"
                | "app"
                | "bin"
                | "binaries"
                | "application"
                | "content"
                | "payload"
                | "payloads"
                | "mac"
                | "macos"
                | "osx"
                | "win"
                | "windows"
                | "linux"
                | "pc"
                | "cd"
                | "dvd"
                | "disk"
                | "disk1"
                | "disk2"
                | "disc"
                | "disc1"
                | "volume"
        )
}

/// Turn a zip stem / folder name into a readable title.
pub fn humanize_title(raw: &str) -> String {
    let mut s = raw.trim().to_string();
    if s.is_empty() {
        return "Imported Game".into();
    }

    // Strip platform / build suffixes common on zip packs
    for suffix in [
        "-mac", "-win", "-linux", "-pc", "-osx", "-macos", "-windows",
        "_mac", "_win", "_linux", "_pc", "pub-mac", "pub-win",
    ] {
        if s.to_ascii_lowercase().ends_with(suffix) {
            s = s[..s.len() - suffix.len()].to_string();
        }
    }
    // Strip trailing version: -1.210 / _v1.2 / -v0.9.1pub
    // repeatedly strip -digits at end sections
    if let Some(pos) = s.rfind(['-', '_']) {
        let tail = &s[pos + 1..];
        let is_digit_tail = tail.chars().next().is_some_and(|c| c.is_ascii_digit());
        let is_v_digit_tail = tail.to_ascii_lowercase().starts_with('v')
            && tail.chars().nth(1).is_some_and(|c| c.is_ascii_digit());
        if is_digit_tail || is_v_digit_tail {
            s = s[..pos].to_string();
        }
    }

    s = s.replace(['_', '+', '.'], " ");

    // Insert spaces in CamelCase / PascalCase: AfterschoolAstronomy → Afterschool Astronomy
    let mut spaced = String::new();
    let chars: Vec<char> = s.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if i > 0 && c.is_uppercase() {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).map(|n| n.is_lowercase()).unwrap_or(false);
            if prev.is_lowercase() || (prev.is_uppercase() && next_lower) {
                spaced.push(' ');
            }
        }
        spaced.push(c);
    }
    s = spaced;

    while s.contains("  ") {
        s = s.replace("  ", " ");
    }
    s.trim().to_string()
}

pub fn extract_title(game_path: &Path, engine: &Engine) -> String {
    title_extract::discover_title(game_path, engine).0
}

/// Reject zip entries that would escape `target_dir` (zip slip).
fn safe_join(target_dir: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative.is_absolute() {
        return Err(format!(
            "Unsafe zip entry path rejected: {}",
            relative.display()
        ));
    }
    for comp in relative.components() {
        match comp {
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!(
                    "Unsafe zip entry path rejected: {}",
                    relative.display()
                ));
            }
            Component::CurDir | Component::Normal(_) => {}
        }
    }

    if cfg!(windows) && !windows_can_store(relative) {
        return Err(format!("Windows can’t store a file with this name, so the ZIP wasn’t unpacked: {}", relative.display()));
    }

    let candidate = target_dir.join(relative);
    let normalized = normalize_path(&candidate);
    let target_norm = normalize_path(target_dir);

    if normalized.starts_with(&target_norm) {
        Ok(candidate)
    } else {
        Err(format!(
            "Unsafe zip entry path rejected: {}",
            relative.display()
        ))
    }
}

/// Whether Windows keeps a file under the name given. A colon makes a hidden stream inside
/// another file, which no check of the title's files would see. A device name writes to the
/// device, and a name of only dots and spaces may be taken for a parent folder.
fn windows_can_store(relative: &Path) -> bool {
    relative.to_string_lossy().split(['/', '\\']).filter(|name| !name.is_empty()).all(|name| {
        let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let port = stem.strip_prefix("COM").or(stem.strip_prefix("LPT"));
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || port.is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
        !name.contains(':') && !name.trim_matches(['.', ' ']).is_empty() && !device
    })
}

/// Whether Windows keeps a file under exactly this name. It drops a dot or a space at the end.
pub(crate) fn windows_keeps_name(name: &str) -> bool {
    windows_can_store(Path::new(name)) && !name.ends_with(['.', ' '])
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            Component::Normal(c) => out.push(c),
        }
    }
    out
}

/// Heuristic score: higher is more likely the real game root.
fn score_game_candidate(path: &Path) -> i32 {
    let mut score = 0;
    let engine = detect_engine(path);
    if engine != Engine::Other {
        score += 100;
    }

    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if is_junk_name(&name) {
        score -= 200;
    } else if is_generic_title(&name) {
        score -= 20;
    } else {
        score += 5;
    }

    // Executables / app bundles suggest a launchable root
    let files = GameFiles::title(path);
    for item in files.items(path) {
        let p = item.path();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "exe" | "app" | "bat" | "cmd" | "sh") {
            score += 15;
        }
        if ext == "app" || (item.is_dir() && p.extension().is_some_and(|e| e == "app")) {
            score += 25;
        }
    }

    // Packed data next to launchers
    if files.is_dir(&path.join("game")) {
        score += 20;
    }
    if files.is_dir(&path.join("renpy")) {
        score += 30;
    }
    if files.is_dir(&path.join("www")) {
        score += 20;
    }

    // Prefer shallower paths slightly (encoded outside via depth penalty)
    score
}

/// A macOS application bundle: a `<Name>.app` directory with a `Contents` folder.
pub(crate) fn is_app_bundle(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
        && GameFiles::title(path).is_dir(&path.join("Contents"))
}

pub fn bundle_import_warning(root: &Path) -> Option<String> {
    if !is_app_bundle(root) || crate::cores::host::app_bundle_executable(&GameFiles::title(root), root).is_some() {
        return None;
    }
    Some(format!(
        "Imported {}, but VNCove couldn’t find a Mac executable in Contents/MacOS. Import a complete copy to launch it natively.",
        root.file_name()?.to_string_lossy()
    ))
}

/// After extract, pick the real game root (skip autorun/setup trees).
///
/// An app bundle is launched as a unit, so it is its own root: the folders inside it are
/// not wrapper folders to descend through.
pub fn resolve_game_root(extracted: &Path) -> PathBuf {
    if is_app_bundle(extracted) {
        return extracted.to_path_buf();
    }

    let mut best_score = score_game_candidate(extracted);
    let mut best_depth: usize = 0;
    let mut best_path = extracted.to_path_buf();

    let files = GameFiles::title(extracted);
    let Ok(walk) = files.walk(extracted) else { return best_path };
    let mut it = walk
        .min_depth(1)
        .max_depth(6)
        .into_iter();
    while let Some(entry) = it.next() {
        let Ok(entry) = entry else {
            continue;
        };
        if !entry.file_type().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy();
        if is_junk_name(&name) {
            continue; // never treat junk as root
        }
        let score = score_game_candidate(entry.path());
        let depth = entry.depth();
        if score > best_score || (score == best_score && depth < best_depth) {
            best_score = score;
            best_depth = depth;
            best_path = entry.path().to_path_buf();
        }
        if is_app_bundle(entry.path()) {
            it.skip_current_dir();
        }
    }

    // If we only have weak scores, try single non-junk child
    if best_score < 50 {
        // A program here needs the folders beside it.
        if batch::has_launchable_file(extracted) {
            return extracted.to_path_buf();
        }
        let mut children = files.items(extracted);
        children.retain(|item| item.is_dir() && !is_junk_name(&item.name()));
        if children.len() == 1 {
            return resolve_game_root(&children[0].path());
        }
    }

    best_path
}

fn pick_title(zip_stem: &str, game_root: &Path) -> String {
    let engine = detect_engine(game_root);
    // Prefer Ren'Py / plist / readme over humanized zip stems
    if let Some(meta) = title_extract::discover_metadata_title(game_root, &engine) {
        return meta;
    }

    let folder = game_root
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let from_folder = humanize_title(&folder);
    let from_zip = humanize_title(zip_stem);

    if !is_generic_title(&folder) && !folder.is_empty() {
        // Prefer a distinctive folder name when it's real content
        if engine != Engine::Other || score_game_candidate(game_root) >= 50 {
            return from_folder;
        }
    }
    if !from_zip.is_empty() && !is_generic_title(zip_stem) {
        return from_zip;
    }
    if !from_folder.is_empty() && !is_generic_title(&folder) {
        return from_folder;
    }
    if !from_zip.is_empty() {
        return from_zip;
    }
    "Imported Game".into()
}

/// Unique extract destination under library so re-imports don't collide.
#[allow(clippy::disallowed_methods, reason = "looks for a free name in the reader’s library")]
pub(crate) fn unique_target_dir(library_path: &Path, folder_name: &str) -> PathBuf {
    let base = library_path.join(folder_name);
    if !base.exists() {
        return base;
    }
    for i in 2..1000 {
        let candidate = library_path.join(format!("{folder_name}-{i}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    library_path.join(format!(
        "{folder_name}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ))
}

/// Limits what an archive may unpack to, so a small crafted ZIP cannot fill the disk.
pub(crate) struct UnpackBudget {
    remaining: u64,
}

impl UnpackBudget {
    /// Any archive may unpack to this much, whatever its size.
    const BASE: u64 = 1024 * 1024 * 1024;
    /// Beyond [`Self::BASE`], bytes allowed per archive byte. Game data is mostly compressed
    /// images, audio and video, so real titles stay far below this.
    const RATIO: u64 = 20;
    const MAX_ENTRIES: usize = 500_000;

    /// Read an entry, stopping one byte past what is left, so that [`Self::spend`] notices.
    pub(crate) fn limit<R: io::Read>(&self, entry: R) -> io::Take<R> {
        entry.take(self.remaining.saturating_add(1))
    }

    pub(crate) fn spend(&mut self, bytes: u64) -> Result<(), String> {
        self.remaining = self.remaining.checked_sub(bytes).ok_or(
            "This ZIP unpacks to far more than its size suggests, so VNCove stopped. Unzip it yourself and import the folder if you trust it.",
        )?;
        Ok(())
    }

    pub(crate) fn new(archive_bytes: u64, entries: usize) -> Result<Self, String> {
        Self::with_base(Self::BASE, archive_bytes, entries)
    }

    fn with_base(base: u64, archive_bytes: u64, entries: usize) -> Result<Self, String> {
        if entries > Self::MAX_ENTRIES {
            return Err("This ZIP lists too many files to import.".into());
        }
        Ok(Self { remaining: base.saturating_add(archive_bytes.saturating_mul(Self::RATIO)) })
    }

    /// Copy one entry, counting the bytes really unpacked and not the size the ZIP claims.
    pub(crate) fn copy(&mut self, entry: impl io::Read, out: &mut impl io::Write) -> Result<(), String> {
        let copied = io::copy(&mut self.limit(entry), out).map_err(|e| e.to_string())?;
        self.spend(copied)
    }
}

/// Read a whole file or archive entry, or nothing if it holds more than `max` bytes. A game writes
/// its own saves, and a tiny one can unpack to gigabytes.
pub(crate) fn read_capped(from: impl io::Read, max: u64) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    from.take(max + 1).read_to_end(&mut data).ok()?;
    (data.len() as u64 <= max).then_some(data)
}

/// Shown for an archive that can't be read through, however that turns out.
pub const DAMAGED_ZIP: &str =
    "This ZIP is damaged or incomplete. Download it again or choose an extracted folder.";

/// Shown for an archive with a kind of compression that can't be unpacked here.
pub const UNREADABLE_ZIP: &str =
    "VNCove can’t open this ZIP. Extract it yourself and choose the folder instead.";

pub const LOCKED_ZIP: &str =
    "This ZIP has a password. Extract it yourself and choose the folder instead.";

/// Whether any file in the ZIP needs a password. Reads only the index.
pub fn is_locked_zip<R: io::Read + io::Seek>(archive: &mut ZipArchive<R>) -> bool {
    (0..archive.len()).any(|i| archive.by_index_raw(i).is_ok_and(|entry| entry.encrypted()))
}

fn entry_error(error: zip::result::ZipError) -> String {
    use zip::result::ZipError;
    match error {
        ZipError::Io(_) | ZipError::InvalidArchive(_) => DAMAGED_ZIP.into(),
        _ => UNREADABLE_ZIP.into(),
    }
}

/// Extract zip into library_path and return game root + title + engine.
/// `on_progress` is called with (files_done, files_total).
pub fn import_zip<F>(
    zip_path: &Path,
    library_path: &Path,
    on_progress: F,
) -> Result<ImportResult, String>
where
    F: FnMut(ImportProgress),
{
    import_zip_with_base(zip_path, library_path, UnpackBudget::BASE, on_progress)
}

#[allow(clippy::disallowed_methods, reason = "unpacks into a new folder that no game has run in yet")]
fn import_zip_with_base<F>(
    zip_path: &Path,
    library_path: &Path,
    base: u64,
    mut on_progress: F,
) -> Result<ImportResult, String>
where
    F: FnMut(ImportProgress),
{
    if !zip_path.exists() {
        return Err(format!("Zip not found: {}", zip_path.display()));
    }
    if !zip_path.is_file() {
        return Err(format!("Not a file: {}", zip_path.display()));
    }
    let ext = zip_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext != "zip" {
        return Err(
            "Only ZIP files are supported. Extract the archive first, then import the folder.".into(),
        );
    }

    if !library_path.exists() {
        fs::create_dir_all(library_path).map_err(|e| e.to_string())?;
    }

    on_progress(ImportProgress {
        stage: "opening".into(),
        current: 0,
        total: 0,
        message: "Importing…".into(),
    });

    let file = fs::File::open(zip_path).map_err(|e| format!("Failed to open zip: {e}"))?;
    let archive_bytes = file.metadata().map_err(|e| e.to_string())?.len();
    let mut archive =
        ZipArchive::new(file).map_err(|_| DAMAGED_ZIP.to_string())?;

    let total = archive.len() as u64;
    if total == 0 {
        return Err("Zip archive is empty".into());
    }
    if is_locked_zip(&mut archive) {
        return Err(LOCKED_ZIP.into());
    }
    let mut budget = UnpackBudget::with_base(base, archive_bytes, archive.len())?;

    let folder_name = zip_path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();
    let folder_name = if folder_name.is_empty() {
        "imported-game".to_string()
    } else {
        // Sanitize path-hostile characters in stem
        folder_name
            .chars()
            .map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            })
            .collect()
    };
    let target_dir = unique_target_dir(library_path, &folder_name);
    fs::create_dir(&target_dir).map_err(|e| e.to_string())?;

    on_progress(ImportProgress {
        stage: "extracting".into(),
        current: 0,
        total,
        message: "Unpacking…".into(),
    });

    // The folder was created above for this import, so a failed one can be removed whole.
    if let Err(e) = unpack(&mut archive, &target_dir, &mut budget, &mut on_progress) {
        let _ = fs::remove_dir_all(&target_dir);
        return Err(e);
    }

    on_progress(ImportProgress {
        stage: "analyzing".into(),
        current: total,
        total,
        message: "Finishing…".into(),
    });

    // Fix macOS apps that lost execute bits even when zip modes were missing
    crate::cores::host::repair_launch_permissions(&target_dir);

    let game_root = resolve_game_root(&target_dir);
    crate::cores::host::repair_launch_permissions(&game_root);

    #[cfg(any(target_os = "macos", windows))]
    crate::cores::host::carry_quarantine(zip_path, &target_dir);

    let engine = detect_engine(&game_root);
    let title = pick_title(&folder_name, &game_root);

    on_progress(ImportProgress {
        stage: "done".into(),
        current: total,
        total,
        message: "Done".into(),
    });

    Ok(ImportResult {
        game_root,
        title,
        engine,
    })
}

/// Notes a failed read, which is the archive's fault, apart from a failed write, which isn't.
struct Entry<R> {
    from: R,
    failed: bool,
}

impl<R: io::Read> io::Read for Entry<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let read = self.from.read(buf);
        self.failed |= read.as_ref().is_err_and(|e| e.kind() != io::ErrorKind::Interrupted);
        read
    }
}

/// A ZIP has dates without a time zone. Taken as local, one may still lie ahead, and then says nothing.
fn date_in_zip(date: zip::DateTime) -> Option<std::time::SystemTime> {
    use chrono::TimeZone;
    let (year, month, day) = (date.year().into(), date.month().into(), date.day().into());
    let local = chrono::Local.with_ymd_and_hms(year, month, day, date.hour().into(), date.minute().into(), date.second().into());
    local.earliest().map(std::time::SystemTime::from).filter(|date| *date <= std::time::SystemTime::now())
}

/// Write every entry of `archive` under `target_dir`, a new folder. Links in the ZIP become plain
/// files, so none can lead out of it.
#[allow(clippy::disallowed_methods, reason = "unpacks into a new folder that no game has run in yet")]
fn unpack<F>(
    archive: &mut ZipArchive<fs::File>,
    target_dir: &Path,
    budget: &mut UnpackBudget,
    on_progress: &mut F,
) -> Result<(), String>
where
    F: FnMut(ImportProgress),
{
    let total = archive.len() as u64;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(entry_error)?;
        let raw_name = file.name().map_err(entry_error)?.into_owned();
        // The library only says so when the entry is read, where it looks like damage.
        if !zip::SUPPORTED_COMPRESSION_METHODS.contains(&file.compression()) {
            return Err(UNREADABLE_ZIP.into());
        }

        // Skip AppleDouble / junk metadata entries
        if raw_name.contains("__MACOSX")
            || raw_name.contains("/._")
            || raw_name.eq_ignore_ascii_case("autorun.inf")
            || raw_name.to_ascii_lowercase().ends_with("/autorun.inf")
        {
            let current = (i as u64) + 1;
            if current == 1 || current == total || current.is_multiple_of(25) {
                on_progress(ImportProgress {
                    stage: "extracting".into(),
                    current,
                    total,
                    message: "Unpacking…".into(),
                });
            }
            continue;
        }

        // Prefer enclosed_name (handles Windows separators, strips abs paths / ..)
        let relative = match file.enclosed_name() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => {
                return Err(format!("Unsafe zip entry path rejected: {raw_name}"));
            }
        };

        let outpath = safe_join(target_dir, &relative)?;

        if file.is_dir() || raw_name.ends_with('/') || raw_name.ends_with('\\') {
            fs::create_dir_all(&outpath).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = outpath.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let unix_mode = file.unix_mode();
            let date = file.last_modified().and_then(date_in_zip);
            {
                let mut outfile = fs::File::create(&outpath)
                    .map_err(|e| format!("Failed to write {}: {e}", outpath.display()))?;
                let mut entry = Entry { from: &mut file, failed: false };
                if let Err(why) = budget.copy(&mut entry, &mut outfile) {
                    return Err(if entry.failed { DAMAGED_ZIP.into() } else { why });
                }
                // Continue and sync go by the date of a save. Not every drive can keep it.
                if let Some(date) = date {
                    let _ = outfile.set_modified(date);
                }
            }
            // Restore +x from zip metadata (mac .app binaries break without this)
            crate::cores::host::apply_zip_unix_mode(&outpath, unix_mode);
        }

        let current = (i as u64) + 1;
        if current == 1 || current == total || current.is_multiple_of(25) {
            on_progress(ImportProgress {
                stage: "extracting".into(),
                current,
                total,
                message: "Unpacking…".into(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn detect_engine_missing_dir_returns_other() {
        let path = PathBuf::from("/nonexistent/path/that/should/not/exist/vn_reader_test");
        assert_eq!(detect_engine(&path), Engine::Other);
    }

    /// A save that a game ships with must not look newer than the reader's own.
    #[test]
    fn unpacked_files_keep_their_dates() {
        let temp = tempfile::tempdir().unwrap();
        let pack = temp.path().join("Title.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&pack).unwrap());
        for (name, year) in [("Title/game/saves/1-1-LT1.save", 2024), ("Title/game/script.rpy", 2100)] {
            let date = zip::DateTime::from_date_and_time(year, 5, 6, 7, 8, 10).unwrap();
            zip.start_file(name, SimpleFileOptions::default().last_modified_time(date)).unwrap();
        }
        zip.finish().unwrap();
        let root = import_zip(&pack, &temp.path().join("library"), |_| {}).unwrap().game_root;
        let date = |file: &str| chrono::DateTime::<chrono::Local>::from(fs::metadata(root.join(file)).unwrap().modified().unwrap());
        assert_eq!(date("game/saves/1-1-LT1.save").format("%F %T").to_string(), "2024-05-06 07:08:10");
        assert!(date("game/script.rpy") <= chrono::Local::now(), "nothing is from the future");
    }

    #[test]
    fn zip_slip_rejected() {
        let tmp = std::env::temp_dir().join(format!("vn_reader_zip_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let zip_path = tmp.join("evil.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("../outside.txt", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"pwned").unwrap();
            zip.finish().unwrap();
        }

        let library = tmp.join("library");
        fs::create_dir_all(&library).unwrap();
        let result = import_zip(&zip_path, &library, |_| {});
        assert!(result.is_err(), "zip slip should be rejected: {:?}", result);

        let outside = tmp.join("outside.txt");
        assert!(!outside.exists(), "malicious file must not be written outside target");

        let _ = fs::remove_dir_all(&tmp);
    }

    /// Windows reads `Title.exe:x` as a hidden stream of `Title.exe`, and `NUL` as a device.
    #[test]
    fn names_windows_would_not_store_as_files_are_recognised() {
        for name in ["Title.exe:Zone.Identifier", "game/a:b/c.rpy", "game/::$INDEX_ALLOCATION", "game/NUL", "aux.rpy",
            "game/com1.txt", "game/.. /x", "game/.../x", "CONOUT$"] {
            assert!(!windows_can_store(Path::new(name)), "{name}");
        }
        for name in ["game/script.rpy", "Part 1./x", "game/console.rpy", "game/com10.png", "game/auxiliary/nul_a.png"] {
            assert!(windows_can_store(Path::new(name)), "{name}");
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_zip_cannot_hide_a_stream_beside_a_program() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let zip_path = dir.path().join("build.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        for name in ["Title.exe", "Title.exe:hidden"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(b"x").unwrap();
        }
        zip.finish().unwrap();
        let library = dir.path().join("library");
        assert!(import_zip(&zip_path, &library, |_| {}).is_err());
        assert_eq!(fs::read_dir(&library).unwrap().count(), 0);
    }

    #[test]
    fn safe_join_blocks_parent_escape() {
        let target = PathBuf::from("/tmp/library/game");
        assert!(safe_join(&target, Path::new("../evil.txt")).is_err());
        assert!(safe_join(&target, Path::new("ok/file.txt")).is_ok());
    }

    #[test]
    fn a_damaged_zip_entry_reads_like_any_other_damaged_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("damaged.zip");
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        zip.start_file("game/script.rpy", options).unwrap();
        zip.write_all(b"label start: return").unwrap();
        zip.finish().unwrap();

        // Change the entry's data, so it no longer matches its checksum.
        let mut bytes = fs::read(&zip_path).unwrap();
        let at = bytes.windows(5).position(|w| w == b"label").unwrap();
        bytes[at] = b'L';
        fs::write(&zip_path, bytes).unwrap();

        let library = tmp.path().join("library");
        let error = import_zip(&zip_path, &library, |_| {}).err().unwrap();
        assert_eq!(error, DAMAGED_ZIP);
        assert_eq!(fs::read_dir(&library).unwrap().count(), 0, "a part import was left behind");
    }

    #[test]
    fn a_zip_entry_that_cannot_be_opened_is_reported_in_plain_words() {
        let tmp = tempfile::tempdir().unwrap();
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        let zip_path = tmp.path().join("entry.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        zip.start_file("game/script.rpy", options).unwrap();
        zip.write_all(b"label start: return").unwrap();
        zip.finish().unwrap();
        let good = fs::read(&zip_path).unwrap();
        let import = |bytes: &[u8]| {
            fs::write(&zip_path, bytes).unwrap();
            import_zip(&zip_path, &tmp.path().join("library"), |_| {}).err().unwrap()
        };

        // The entry's own header is gone, though the index at the end still reads.
        let mut broken = good.clone();
        broken[0] = b'X';
        assert_eq!(import(&broken), DAMAGED_ZIP);

        // A password, and a compression method that can't be read. Both the entry's header and
        // the index say which.
        let index = good.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        for (local, central, value, reason) in [(6, 8, 1, LOCKED_ZIP), (8, 10, 1, UNREADABLE_ZIP)] {
            let mut other = good.clone();
            other[local] |= value;
            other[index + central] |= value;
            assert_eq!(import(&other), reason);
            // The import window says so as soon as the file is chosen.
            let chosen = crate::analyze_path(&zip_path);
            assert_eq!(chosen.err().as_deref(), (reason == LOCKED_ZIP).then_some(LOCKED_ZIP));
        }
    }

    #[test]
    fn import_zip_nested_root_resolves_game() {
        let tmp = std::env::temp_dir().join(format!(
            "vn_reader_zip_nested_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let zip_path = tmp.join("CoolVN.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.add_directory("CoolVN-1.0/game/", SimpleFileOptions::default())
                .unwrap();
            zip.start_file("CoolVN-1.0/game/script.rpyc", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"fake").unwrap();
            zip.finish().unwrap();
        }

        let library = tmp.join("library");
        fs::create_dir_all(&library).unwrap();
        let result = import_zip(&zip_path, &library, |_| {}).expect("import should succeed");
        assert_eq!(result.engine, Engine::RenPy, "root={:?}", result.game_root);
        assert!(
            result.game_root.ends_with("CoolVN-1.0"),
            "root={:?}",
            result.game_root
        );
        assert!(!result.title.eq_ignore_ascii_case("autorun"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn resolve_skips_autorun_prefers_game() {
        let tmp = std::env::temp_dir().join(format!(
            "vn_reader_autorun_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp);
        let root = tmp.join("My Cool Novel");
        fs::create_dir_all(root.join("autorun")).unwrap();
        fs::write(root.join("autorun").join("setup.exe"), b"x").unwrap();
        fs::create_dir_all(root.join("My Cool Novel").join("game")).unwrap();
        fs::write(
            root.join("My Cool Novel").join("game").join("script.rpyc"),
            b"x",
        )
        .unwrap();
        fs::create_dir_all(root.join("My Cool Novel").join("renpy")).unwrap();

        let resolved = resolve_game_root(&root);
        assert!(
            resolved.ends_with("My Cool Novel"),
            "resolved={resolved:?}"
        );
        assert_eq!(detect_engine(&resolved), Engine::RenPy);
        assert!(!resolved.ends_with("autorun"));

        let _ = fs::remove_dir_all(&tmp);
    }

    /// Writes a launchable-looking macOS app bundle under `parent` and returns its path.
    fn write_app_bundle(parent: &Path, name: &str) -> PathBuf {
        let app = parent.join(format!("{name}.app"));
        let contents = app.join("Contents");
        fs::create_dir_all(contents.join("MacOS")).unwrap();
        fs::create_dir_all(contents.join("Resources")).unwrap();
        fs::write(contents.join("MacOS").join(name), b"#!/bin/sh\n").unwrap();
        fs::write(contents.join("Info.plist"), b"<plist></plist>").unwrap();
        app
    }

    #[test]
    fn import_warns_only_for_bundles_without_a_launcher() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("Cogworks.app");
        fs::create_dir_all(app.join("Contents/Resources/saves")).unwrap();
        let warning = bundle_import_warning(&resolve_game_root(tmp.path())).unwrap();
        assert!(warning.contains("Cogworks.app"));
        assert!(warning.contains("Contents/MacOS"));
        fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        fs::write(app.join("Contents/MacOS/zsync"), b"helper").unwrap();
        assert!(bundle_import_warning(&app).is_some());
        assert!(bundle_import_warning(&write_app_bundle(tmp.path(), "Working")).is_none());
        assert!(bundle_import_warning(tmp.path()).is_none());
    }

    // A nested folder that outscores the bundle must not replace it as the root.
    #[test]
    fn resolve_keeps_selected_app_bundle_over_higher_scoring_nested_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let app = write_app_bundle(tmp.path(), "Cogworks");
        let nested = app
            .join("Contents")
            .join("Resources")
            .join("saves")
            .join("mods")
            .join("example-mod");
        fs::create_dir_all(nested.join("game")).unwrap();
        fs::write(nested.join("run.sh"), b"#!/bin/sh\n").unwrap();
        assert!(
            score_game_candidate(&nested) > score_game_candidate(&app),
            "the fixture needs a nested folder that outscores the bundle"
        );

        assert_eq!(resolve_game_root(&app), app);
    }

    // The layout from the report. The bundle holds a single chain of folders down to
    // `saves`, which the weak-score single-child fallback used to follow.
    #[test]
    fn resolve_keeps_selected_app_bundle_with_single_child_chain() {
        let tmp = tempfile::tempdir().unwrap();
        let app = tmp.path().join("Cogworks.app");
        let saves = app.join("Contents").join("Resources").join("saves");
        for dir in ["maps", "mods", "saves", "schematics"] {
            fs::create_dir_all(saves.join(dir)).unwrap();
        }
        fs::write(saves.join("settings.bin"), b"x").unwrap();

        assert_eq!(resolve_game_root(&app), app);
    }

    // Descending past a wrapper folder stops at the bundle instead of entering it.
    #[test]
    fn resolve_stops_at_app_bundle_inside_wrapper_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let wrapper = tmp.path().join("Cogworks");
        fs::create_dir_all(&wrapper).unwrap();
        let app = write_app_bundle(&wrapper, "Cogworks");

        assert_eq!(resolve_game_root(&wrapper), app);
    }

    // A zip that holds only a generic app imports with the bundle as its root.
    #[test]
    fn import_zip_generic_app_bundle_is_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("Cogworks.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            for name in [
                "Cogworks.app/Contents/Info.plist",
                "Cogworks.app/Contents/MacOS/Cogworks",
                "Cogworks.app/Contents/Resources/desktop.jar",
            ] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(b"x").unwrap();
            }
            zip.finish().unwrap();
        }

        let library = tmp.path().join("library");
        let result = import_zip(&zip_path, &library, |_| {}).expect("import should succeed");
        assert_eq!(
            result.game_root,
            library.join("Cogworks").join("Cogworks.app")
        );
    }

    // Ren'Py roots are unchanged: a wrapper folder around a Ren'Py bundle stays the root,
    // and so does a Ren'Py bundle that is picked directly.
    #[test]
    fn resolve_keeps_renpy_roots_around_app_bundles() {
        let tmp = tempfile::tempdir().unwrap();
        let wrapper = tmp.path().join("CoolVN-1.0-mac");
        let app = wrapper.join("CoolVN.app");
        let autorun = app.join("Contents").join("Resources").join("autorun");
        fs::create_dir_all(autorun.join("game")).unwrap();
        fs::create_dir_all(autorun.join("renpy")).unwrap();
        fs::create_dir_all(app.join("Contents").join("MacOS")).unwrap();
        fs::write(autorun.join("game").join("script.rpyc"), b"x").unwrap();
        fs::write(autorun.join("game").join("archive.rpa"), b"x").unwrap();

        assert_eq!(resolve_game_root(&wrapper), wrapper);
        assert_eq!(detect_engine(&wrapper), Engine::RenPy);
        assert_eq!(resolve_game_root(&app), app);
        assert_eq!(detect_engine(&app), Engine::RenPy);
    }

    // A folder that only has an `.app` name is still a wrapper to descend through.
    #[test]
    fn a_program_keeps_the_folder_beside_it() {
        let tmp = tempfile::tempdir().unwrap();
        for (name, program) in [("Paper Boat", "Paper Boat.exe"), ("Quiet Orchard", "start.sh")] {
            let game = tmp.path().join(name);
            fs::create_dir_all(game.join("assets")).unwrap();
            fs::write(game.join(program), "x").unwrap();
            // A tool the game comes with.
            fs::write(game.join("assets/viewer.exe"), "x").unwrap();
            assert_eq!(resolve_game_root(&game), game);
            // A folder that only wraps the game is still left out.
            let wrapper = tmp.path().join(format!("{name} wrapper"));
            fs::create_dir_all(&wrapper).unwrap();
            fs::rename(&game, wrapper.join(name)).unwrap();
            fs::write(wrapper.join("readme.txt"), "x").unwrap();
            assert_eq!(resolve_game_root(&wrapper), wrapper.join(name));
        }
        // Whether the system can start it here doesn't matter.
        for program in ["Some Game.arm64", "Some Game.x86_64", "Crash Course.exe", "Reinstalled.exe", "The Last Install.exe", "The Installer.exe"] {
            // The folder doesn’t have to share the name.
            let game = tmp.path().join(format!("release {program}"));
            fs::create_dir_all(game.join("assets")).unwrap();
            fs::write(game.join(program), "x").unwrap();
            assert_eq!(resolve_game_root(&game), game);
        }
    }

    #[test]
    fn an_installer_beside_a_game_is_not_the_game() {
        for helper in ["install.exe", "Font Installer.exe", "install.sh", "Install_Fonts.exe", "setup.exe", "._Real Game.exe",
            "uninstallzebra.exe", "vcredistx86.exe", "unins000.exe", "crashrpt.exe", "oalinst_redist.exe"] {
            let tmp = tempfile::tempdir().unwrap();
            let (pack, game) = (tmp.path().join("Pack"), tmp.path().join("Pack/Real Game"));
            for dir in ["assets", "lib"] {
                fs::create_dir_all(game.join(dir)).unwrap();
            }
            fs::write(game.join("Real Game.exe"), "x").unwrap();
            fs::write(pack.join(helper), "x").unwrap();
            assert_eq!(resolve_game_root(&pack), game, "{helper}");
            assert_eq!(crate::cores::host::find_windows_exe(&game), Some(game.join("Real Game.exe")));
            // Also if another folder is around the game.
            let wrapped = tempfile::tempdir().unwrap();
            fs::create_dir_all(wrapped.path().join("outer/inner/Real Game")).unwrap();
            fs::write(wrapped.path().join("outer/inner/Real Game/Real Game.exe"), "x").unwrap();
            fs::write(wrapped.path().join(helper), "x").unwrap();
            assert_eq!(resolve_game_root(wrapped.path()), wrapped.path().join("outer/inner/Real Game"), "{helper}");
            // Batch import offers the same folder.
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let found = batch::discover_batch_sources(&[tmp.path().to_path_buf()], &[], "scan", &cancel, |_| {}, |_| {});
            let found: Vec<_> = found.candidates.iter().map(|c| PathBuf::from(&c.source_path)).collect();
            assert_eq!(found, [game], "{helper}");
        }
    }

    #[test]
    fn resolve_descends_through_folder_named_like_an_app() {
        let tmp = tempfile::tempdir().unwrap();
        let wrapper = tmp.path().join("CoolVN.app");
        let game_root = wrapper.join("CoolVN-1.0");
        fs::create_dir_all(game_root.join("game")).unwrap();
        fs::write(game_root.join("game").join("script.rpyc"), b"x").unwrap();

        assert_eq!(resolve_game_root(&wrapper), game_root);
    }

    /// Writes the files an RPG Maker MV project keeps next to `data/` and `js/`.
    fn write_rpg_maker_project(content_root: &Path, game_title: &str) {
        fs::create_dir_all(content_root.join("data")).unwrap();
        fs::create_dir_all(content_root.join("js")).unwrap();
        fs::write(
            content_root.join("data").join("System.json"),
            format!(r#"{{"gameTitle":"{game_title}","versionId":12345}}"#),
        )
        .unwrap();
        fs::write(content_root.join("js").join("rpg_core.js"), b"//").unwrap();
        fs::write(content_root.join("index.html"), b"<html></html>").unwrap();
    }

    // Root layout. The picked folder is the web export itself, so its name is `www`
    // and the folder name used to become the title.
    #[test]
    fn rpg_maker_root_layout_takes_title_from_system_json() {
        let tmp = tempfile::tempdir().unwrap();
        let picked = tmp.path().join("www");
        write_rpg_maker_project(&picked, "Quillmoor");

        let root = resolve_game_root(&picked);
        assert_eq!(root, picked);
        let engine = detect_engine(&root);
        assert_eq!(engine, Engine::RpgMaker);
        assert_eq!(extract_title(&root, &engine), "Quillmoor");
        // The import command only replaces the wizard's title with a metadata title.
        assert_eq!(
            title_extract::discover_metadata_title(&root, &engine).as_deref(),
            Some("Quillmoor")
        );
    }

    // `www/` layout. The picked folder stays the root and the title comes from
    // `www/data/System.json`, not from either folder name.
    #[test]
    fn rpg_maker_www_layout_takes_title_from_system_json() {
        let tmp = tempfile::tempdir().unwrap();
        let picked = tmp.path().join("html5-export");
        write_rpg_maker_project(&picked.join("www"), "Quillmoor");

        let root = resolve_game_root(&picked);
        assert_eq!(root, picked);
        let engine = detect_engine(&root);
        assert_eq!(engine, Engine::RpgMaker);
        assert_eq!(extract_title(&root, &engine), "Quillmoor");
        assert_eq!(
            title_extract::discover_metadata_title(&root, &engine).as_deref(),
            Some("Quillmoor")
        );
    }

    // A zipped web export named `www.zip` is titled from `System.json` too.
    #[test]
    fn import_zip_rpg_maker_takes_title_from_system_json() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("www.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            zip.start_file("data/System.json", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(br#"{"gameTitle":"Quillmoor"}"#).unwrap();
            zip.start_file("js/rpg_core.js", SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"//").unwrap();
            zip.finish().unwrap();
        }

        let library = tmp.path().join("library");
        let result = import_zip(&zip_path, &library, |_| {}).expect("import should succeed");
        assert_eq!(result.engine, Engine::RpgMaker);
        assert_eq!(result.title, "Quillmoor");
    }

    // A wrapper folder containing an app bundle must never resolve to a folder inside
    // the bundle, even when a nested folder would outscore the bundle.
    #[test]
    fn resolve_wrapper_never_descends_into_app_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let wrapper = tmp.path().join("MyApp-mac");
        fs::create_dir_all(&wrapper).unwrap();
        let app = write_app_bundle(&wrapper, "MyApp");
        let nested = app
            .join("Contents")
            .join("Resources")
            .join("saves")
            .join("mods")
            .join("example-mod");
        fs::create_dir_all(nested.join("game")).unwrap();
        fs::create_dir_all(nested.join("www")).unwrap();
        fs::write(nested.join("run.sh"), b"#!/bin/sh\n").unwrap();
        assert!(
            score_game_candidate(&nested) > score_game_candidate(&wrapper),
            "nested folder must outscore the wrapper to exercise the bug"
        );

        let root = resolve_game_root(&wrapper);
        assert_eq!(root, app);
        assert!(!root.starts_with(app.join("Contents")));
    }

    // RPG Maker MV macOS app bundle keeps the `.app` as its root whether picked directly,
    // wrapped in a folder, or imported from a ZIP, and is detected as RPG Maker.
    #[test]
    fn rpg_maker_mv_app_bundle_resolves_and_detects() {
        let tmp = tempfile::tempdir().unwrap();
        let wrapper = tmp.path().join("Quillmoor-mac");
        fs::create_dir_all(&wrapper).unwrap();
        let app = write_app_bundle(&wrapper, "Quillmoor");
        write_rpg_maker_project(&app.join("Contents").join("Resources").join("app.nw"), "Quillmoor");

        // Direct selection of the .app bundle
        assert_eq!(resolve_game_root(&app), app);
        assert_eq!(detect_engine(&app), Engine::RpgMaker);
        assert_eq!(
            title_extract::discover_metadata_title(&app, &Engine::RpgMaker).as_deref(),
            Some("Quillmoor")
        );

        // Wrapper folder containing the .app bundle
        let root = resolve_game_root(&wrapper);
        assert_eq!(root, app);
        assert_eq!(detect_engine(&root), Engine::RpgMaker);
    }

    // RPG Maker MZ macOS app bundle (`rmmz_core.js`) is detected as RPG Maker and keeps
    // the `.app` bundle as its root.
    #[test]
    fn rpg_maker_mz_app_bundle_resolves_and_detects() {
        let tmp = tempfile::tempdir().unwrap();
        let wrapper = tmp.path().join("Starlight-mac");
        fs::create_dir_all(&wrapper).unwrap();
        let app = write_app_bundle(&wrapper, "Starlight");
        let app_nw = app.join("Contents").join("Resources").join("app.nw");
        fs::create_dir_all(app_nw.join("js")).unwrap();
        fs::write(app_nw.join("js").join("rmmz_core.js"), b"//").unwrap();

        assert_eq!(resolve_game_root(&app), app);
        assert_eq!(detect_engine(&app), Engine::RpgMaker);
        assert_eq!(resolve_game_root(&wrapper), app);
    }

    // Importing a ZIP containing an RPG Maker MV `.app` bundle roots at the `.app` bundle
    // instead of descending into `Contents/Resources/app.nw`.
    #[test]
    fn import_zip_rpg_maker_app_bundle_is_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("Quillmoor-mac.zip");
        {
            let file = fs::File::create(&zip_path).unwrap();
            let mut zip = zip::ZipWriter::new(file);
            for (name, body) in [
                ("Quillmoor.app/Contents/Info.plist", b"<plist></plist>" as &[u8]),
                ("Quillmoor.app/Contents/MacOS/nwjs", b"#!/bin/sh\n"),
                (
                    "Quillmoor.app/Contents/Resources/app.nw/data/System.json",
                    br#"{"gameTitle":"Quillmoor"}"#,
                ),
                ("Quillmoor.app/Contents/Resources/app.nw/js/rpg_core.js", b"//"),
                ("Quillmoor.app/Contents/Resources/app.nw/index.html", b"<html></html>"),
            ] {
                zip.start_file(name, SimpleFileOptions::default()).unwrap();
                zip.write_all(body).unwrap();
            }
            zip.finish().unwrap();
        }

        let library = tmp.path().join("library");
        let result = import_zip(&zip_path, &library, |_| {}).expect("import should succeed");
        assert_eq!(
            result.game_root,
            library.join("Quillmoor-mac").join("Quillmoor.app")
        );
        assert_eq!(result.engine, Engine::RpgMaker);
        assert_eq!(result.title, "Quillmoor");
    }

    #[test]
    fn pick_title_avoids_autorun() {
        let root = PathBuf::from("/library/SomeGame/autorun");
        let title = pick_title("Paper_Petals_Club", &root);
        assert!(
            title.to_lowercase().contains("petals") || title.contains("Petals"),
            "title={title}"
        );
        assert!(!title.eq_ignore_ascii_case("autorun"));
    }

    #[test]
    fn zip_bomb_is_rejected_and_leaves_nothing_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("bomb.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        let block = vec![0u8; 1024 * 1024];
        zip.start_file("game/zeros.bin", SimpleFileOptions::default()).unwrap();
        for _ in 0..8 {
            zip.write_all(&block).unwrap();
        }
        zip.finish().unwrap();

        let library = tmp.path().join("library");
        let err = import_zip_with_base(&zip_path, &library, 1024 * 1024, |_| {}).unwrap_err();
        assert!(err.contains("unpacks to far more"), "{err}");
        assert_eq!(fs::read_dir(&library).unwrap().count(), 0);
    }

    #[test]
    fn unpack_budget_grows_with_the_archive() {
        let mut budget = UnpackBudget::with_base(10, 2, 1).unwrap(); // 10 + 2 * 20
        assert!(budget.copy(&mut &[0u8; 50][..], &mut io::sink()).is_ok());
        assert!(budget.copy(&mut &[0u8; 1][..], &mut io::sink()).is_err());
        assert!(UnpackBudget::new(1, UnpackBudget::MAX_ENTRIES + 1).is_err());
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn unpacked_games_keep_the_quarantine_flag_of_their_zip() {
        use crate::cores::host::{carry_quarantine, quarantine_flag};
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("game.zip");
        let mut zip = zip::ZipWriter::new(fs::File::create(&zip_path).unwrap());
        zip.start_file("Title.app/Contents/MacOS/title", SimpleFileOptions::default()).unwrap();
        zip.write_all(b"binary").unwrap();
        zip.finish().unwrap();
        let out = tmp.path().join("Title.app/Contents/MacOS");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("title"), b"binary").unwrap();

        // Nothing to carry from a file that was never quarantined.
        carry_quarantine(&zip_path, &tmp.path().join("Title.app"));
        assert_eq!(quarantine_flag(&out.join("title")), None);

        let flag = "0081;65000000;Safari;";
        std::process::Command::new("xattr")
            .args(["-w", "com.apple.quarantine", flag])
            .arg(&zip_path)
            .status()
            .unwrap();
        carry_quarantine(&zip_path, &tmp.path().join("Title.app"));
        assert_eq!(quarantine_flag(&out.join("title")).as_deref(), Some(flag));
        assert_eq!(quarantine_flag(&tmp.path().join("Title.app")).as_deref(), Some(flag));
    }
}
