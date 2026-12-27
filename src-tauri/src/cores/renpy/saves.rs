//! Ren'Py save discovery and enrichment.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use zip::ZipArchive;

use crate::cores::SaveCtx;
use crate::game_files::GameFiles;
use crate::sandbox;
use crate::saves::{list_saves_in_dir, mtime_to_rfc3339, read_save_json, SaveSlot, MAX_THUMBNAIL};

const SOURCE_OPTIONS: [&str; 3] = ["options.rpy", "00options.rpy", "gui.rpy"];
const COMPILED_OPTIONS: [&str; 3] = ["options.rpyc", "00options.rpyc", "gui.rpyc"];

/// Operating system families whose Ren'Py builds keep saves in different places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RenpyOs {
    Mac,
    Windows,
    Other,
}

pub(crate) const HOST_RENPY_OS: RenpyOs = if cfg!(target_os = "macos") {
    RenpyOs::Mac
} else if cfg!(target_os = "windows") {
    RenpyOs::Windows
} else {
    RenpyOs::Other
};

/// Folder that holds Ren'Py's per-game save folders, following Ren'Py's own `path_to_saves`:
/// `~/Library/RenPy` on macOS, `%APPDATA%\RenPy` on Windows (or `~/RenPy` without `APPDATA`)
/// and `~/.renpy` elsewhere.
pub(crate) fn renpy_saves_root(os: RenpyOs, home: &Path, appdata: Option<&Path>) -> PathBuf {
    match os {
        RenpyOs::Mac => home.join("Library").join("RenPy"),
        RenpyOs::Windows => appdata.map_or_else(|| home.join("RenPy"), |a| a.join("RenPy")),
        RenpyOs::Other => home.join(".renpy"),
    }
}

/// Ren'Py's save root inside one title's sandbox, given the `HOME` and `APPDATA`
/// that `sandbox::launch_env` sets for the game.
pub(crate) fn sandbox_renpy_saves_root(os: RenpyOs, sandbox_root: &Path) -> PathBuf {
    let appdata = sandbox_root.join("xdg-config");
    renpy_saves_root(os, &sandbox::sandbox_home(sandbox_root), Some(&appdata))
}

/// Ren'Py's save root for games launched outside a sandbox.
pub(crate) fn host_renpy_saves_root() -> Option<PathBuf> {
    let home = sandbox::reader_folder("HOME").or_else(|| sandbox::reader_folder("USERPROFILE"))?;
    let appdata = sandbox::reader_folder("APPDATA");
    Some(renpy_saves_root(HOST_RENPY_OS, &home, appdata.as_deref()))
}

pub fn candidate_dirs(ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
    candidate_dirs_with_host_root(ctx, host_renpy_saves_root().as_deref())
}

fn candidate_dirs_with_host_root(ctx: &SaveCtx<'_>, host_renpy_root: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let title = ctx
        .game_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    let discovered_save_dir = discover_save_directory(ctx.game_path);

    let push = |p: PathBuf, out: &mut Vec<PathBuf>, seen: &mut HashSet<String>| {
        let key = p.to_string_lossy().into_owned();
        if seen.insert(key) {
            out.push(p);
        }
    };

    // Sandbox paths
    if ctx.sandboxed {
        if let Some(ad) = ctx.app_data {
            let renpy_root = sandbox_renpy_saves_root(HOST_RENPY_OS, &sandbox::sandbox_root(ad, ctx.game_id));

            if let Some(ref sdir) = discovered_save_dir {
                push(renpy_root.join(sdir), &mut out, &mut seen);
            }
            push(renpy_root.join(&title), &mut out, &mut seen);
            // In a sandbox, any subfolder in renpy_root (except tokens) belongs exclusively to this game
            for item in ctx.own_files().items(&renpy_root) {
                let name = item.name();
                if item.is_dir() && !name.starts_with('.') && !name.eq_ignore_ascii_case("tokens") {
                    push(item.path(), &mut out, &mut seen);
                }
            }
        }
    }

    // A title that runs from a private copy keeps its second set of saves there.
    if let Some(copy) = ctx.app_data.filter(|_| ctx.sandboxed).and_then(|ad| crate::private_copy::folder(ad, ctx.game_id)) {
        for game in super::project::game_folders(&copy) {
            push(game.join("saves"), &mut out, &mut seen);
        }
    }

    // The reader's own Ren'Py folder. A sandboxed title can't save there, and names the folder
    // itself, so for one VNCove leaves it alone.
    if let Some(renpy_root) = host_renpy_root.filter(|_| !ctx.sandboxed) {
        if let Some(ref sdir) = discovered_save_dir {
            push(renpy_root.join(sdir), &mut out, &mut seen);
        } else if !title.is_empty() {
            push(renpy_root.join(&title), &mut out, &mut seen);
        }
    }

    // In-tree fallbacks
    let mut folders = super::project::game_folders(ctx.game_path);
    if folders.is_empty() {
        folders.push(ctx.game_path.join("game"));
    }
    // Those the title doesn't run from only matter once they hold saves.
    let files = ctx.own_files();
    for (index, saves) in folders.iter().map(|folder| folder.join("saves")).enumerate() {
        if index == 0 || files.is_dir(&saves) {
            push(saves, &mut out, &mut seen);
        }
    }
    push(ctx.game_path.join("saves"), &mut out, &mut seen);

    out
}

/// The folders that hold this title's saves right now, with access to them.
pub(super) fn own_save_dirs(ctx: &SaveCtx<'_>) -> (GameFiles, Vec<PathBuf>) {
    let mut dirs = candidate_dirs(ctx);
    let files = ctx.files_with(&dirs);
    dirs.retain(|dir| files.is_dir(dir));
    (files, dirs)
}

/// These folders, each with the one Ren'Py keeps in it for syncing, and reads too.
fn with_sync(dirs: &[PathBuf]) -> Vec<PathBuf> {
    dirs.iter().flat_map(|dir| [dir.clone(), dir.join("sync")]).collect()
}

/// The copy of a slot that Ren'Py opens: the newest of those in its folders.
pub(super) fn file_to_load(ctx: &SaveCtx<'_>, slot_id: &str) -> Option<(GameFiles, PathBuf)> {
    let (files, dirs) = own_save_dirs(ctx);
    let dirs = with_sync(&dirs);
    let is_slot = |name: &str| name.ends_with(".save") && slot_id_from_filename(name) == slot_id;
    let copies = dirs.iter().flat_map(|dir| files.items(dir)).filter(|item| item.is_file() && is_slot(&item.name()));
    let newest = copies.max_by_key(|item| item.metadata().and_then(|meta| meta.modified()).ok())?.path();
    Some((files, newest))
}

/// Discover Ren'Py `config.save_directory` in loose or archived options scripts.
pub fn discover_save_directory(game_path: &Path) -> Option<String> {
    let files = GameFiles::title(game_path);
    let roots = super::title::renpy_game_roots(game_path);
    for root in &roots {
        for name in SOURCE_OPTIONS {
            let p = root.join(name);
            if let Ok(text) = files.read_to_string(&p) {
                if let Some(dir) = parse_config_save_directory(&text) {
                    return Some(dir);
                }
            }
        }
        // Games that ship only compiled scripts: rebuild `options.rpyc` and read it the same way.
        for name in COMPILED_OPTIONS {
            let source = files.read(&root.join(name)).ok().and_then(|b| super::compiled::rpyc_to_source(&b));
            if let Some(dir) = source.as_deref().and_then(parse_config_save_directory) {
                return Some(dir);
            }
        }
    }
    let walk = files.walk(game_path).ok()?.max_depth(5);
    for entry in walk
        .into_iter()
        .filter_entry(|e| {
            let name = e.file_name().to_string_lossy();
            e.depth() == 0 || !name.starts_with('.')
                && name != "saves"
                && name != "images"
                && name != "audio"
                && name != "voice"
                && name != "tl"
                && name != "cache"
        })
        .filter_map(|e| e.ok())
    {
        let p = entry.path();
        if let Some(fname) = p.file_name().and_then(|s| s.to_str()) {
            if fname == "options.rpy" {
                if let Ok(text) = files.read_to_string(p) {
                    if let Some(dir) = parse_config_save_directory(&text) {
                        return Some(dir);
                    }
                }
            }
        }
    }
    roots.iter().find_map(|root| archived_save_directory(&files, root))
}

fn archived_save_directory(files: &GameFiles, root: &Path) -> Option<String> {
    let mut archives: Vec<_> = files
        .list(root)
        .ok()?
        .iter()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("rpa")))
        .collect();
    archives.sort();

    // Ren'Py searches later-sorted archives first. Read only the options entries.
    for archive in archives.iter().rev() {
        let Some(index) = super::compiled::rpa_index(files, archive) else { continue };
        for name in SOURCE_OPTIONS.into_iter().chain(COMPILED_OPTIONS) {
            let source = index.entries.iter()
                .find(|entry| entry.name == name)
                .and_then(|entry| super::compiled::rpa_read(files, archive, entry))
                .and_then(|bytes| {
                    if name.ends_with(".rpyc") {
                        super::compiled::rpyc_to_source(&bytes)
                    } else {
                        String::from_utf8(bytes).ok()
                    }
                });
            if let Some(dir) = source.as_deref().and_then(parse_config_save_directory) {
                return Some(dir);
            }
        }
    }
    None
}

fn parse_config_save_directory(text: &str) -> Option<String> {
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('#') {
            continue;
        }
        let line = line
            .trim_start_matches("define")
            .trim_start_matches("default")
            .trim_start();
        if let Some(pos) = line.find("config.save_directory") {
            let after = line[pos + "config.save_directory".len()..].trim_start();
            if let Some(eq) = after.strip_prefix('=') {
                let val = eq.trim();
                let clean = val
                    .trim_matches(|c| c == '"' || c == '\'' || c == '“' || c == '”')
                    .trim();
                if !clean.is_empty()
                    && !clean.eq_ignore_ascii_case("None")
                    && sandbox::is_plain_name(clean)
                {
                    return Some(clean.to_string());
                }
            }
        }
    }
    None
}

pub fn list_slots(ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
    list_slots_in_dirs(ctx, &candidate_dirs(ctx))
}

fn list_slots_in_dirs(ctx: &SaveCtx<'_>, dirs: &[PathBuf]) -> Vec<SaveSlot> {
    let mut slots = Vec::new();
    let files = &ctx.files_with(dirs);
    // Of copies of a slot, Ren'Py opens the newest.
    let dirs = with_sync(dirs);
    let mut newest = HashMap::new();
    for dir in dirs.iter().rev() {
        for info in list_saves_in_dir(files, dir) {
            match newest.get(&info.name) {
                Some((date, _)) if *date > info.modified => {}
                _ => drop(newest.insert(info.name, (info.modified, info.path))),
            }
        }
    }

    for dir in &dirs {
        let infos = list_saves_in_dir(files, dir);
        let page_names = super::progress::save_page_names_in_dir(files, dir);
        // Pair LT1sidecars: skip bare -LT1save as primary; attach metadata later
        for info in infos {
            let name = info.name.clone();
            let lower = name.to_ascii_lowercase();
            if lower.contains(".conflict_") || lower.ends_with("-lt1save") || lower.ends_with("_lt1save") {
                continue;
            }
            // Prefer .save files; keep persistent as kind
            let is_save = lower.ends_with(".save");
            let is_persistent = lower == "persistent" || lower.starts_with("persistent.");
            if !is_save && !is_persistent {
                // skip noise unless no extension filter would leave empty dirs with only trash
                continue;
            }
            if newest.get(&name).is_none_or(|(_, path)| *path != info.path) {
                continue;
            }

            let load_slot_id = if is_save && !is_persistent && !lower.starts_with("_tracesave-") {
                Some(slot_id_from_filename(&name))
            } else {
                None
            };
            let kind = classify_kind(&name);
            let (display_name, play_time_secs, screenshot) =
                enrich_save(ctx, files, Path::new(&info.path), &name, dir);

            let ts = mtime_to_rfc3339(info.modified);

            let page_name = load_slot_id
                .as_deref()
                .and_then(|sid| sid.split('-').next())
                .and_then(|page| page_names.get(page))
                .cloned();

            slots.push(SaveSlot {
                id: format!("s:{}", info.path),
                game_id: ctx.game_id.to_string(),
                slot_name: name,
                file_path: info.path,
                screenshot,
                timestamp: ts,
                is_backup: false,
                display_name,
                kind,
                size_bytes: info.size_bytes,
                play_time_secs,
                load_slot_id,
                save_dir: Some(dir.to_string_lossy().into_owned()),
                page_name,
            });
        }
    }

    slots.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    slots
}

fn classify_kind(name: &str) -> String {
    let lower = name.to_ascii_lowercase();
    if lower.starts_with("auto") {
        "auto".into()
    } else if lower.starts_with("quick") {
        "quick".into()
    } else if lower.contains("persistent") {
        "persistent".into()
    } else if lower.ends_with(".save") {
        "slot".into()
    } else {
        "other".into()
    }
}

/// `1-1.save` / `auto-1.save` / `1-1-LT1.save` → slot id for RENPY_AUTO_LOAD
pub fn slot_id_from_filename(name: &str) -> String {
    let mut base = name.to_string();
    if let Some(i) = base.rfind('.') {
        base = base[..i].to_string();
    }
    // strip -LT1 style suffix
    for suffix in ["-LT1", "-LT1save", "_LT1"] {
        if let Some(stripped) = base.strip_suffix(suffix) {
            base = stripped.to_string();
            break;
        }
        let lower = base.to_ascii_lowercase();
        let suf = suffix.to_ascii_lowercase();
        if lower.ends_with(&suf) {
            base = base[..base.len() - suffix.len()].to_string();
            break;
        }
    }
    base
}

fn enrich_save(
    ctx: &SaveCtx<'_>,
    files: &GameFiles,
    path: &Path,
    name: &str,
    dir: &Path,
) -> (Option<String>, Option<i64>, Option<String>) {
    let mut display_name = None;
    let mut play_time = None;
    let mut screenshot = None;

    // LT1 sidecar JSON next to file
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    for side in [
        format!("{stem}-LT1save"),
        format!("{stem}_LT1save"),
        format!("{name}-LT1save"),
    ] {
        let p = dir.join(&side);
        if let Some(v) = files.open(&p).ok().and_then(read_save_json) {
            display_name = display_name.or_else(|| json_save_name(&v));
            play_time = play_time.or_else(|| json_playtime(&v));
        }
    }

    // Zip members of .save
    if path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("save"))
        == Some(true)
    {
        if let Ok(file) = files.open(path) {
            if let Ok(mut archive) = ZipArchive::new(file) {
                // screenshot
                if let Some(ad) = ctx.app_data {
                    if let Some(thumb) = extract_screenshot(&mut archive, ad, ctx.game_id, name) {
                        screenshot = Some(thumb);
                    }
                }
                // json members, among the few files a real save holds
                for i in 0..archive.len().min(64) {
                    if let Ok(entry) = archive.by_index(i) {
                        let Ok(ename) = entry.name() else {
                            continue;
                        };
                        let lower = ename.to_ascii_lowercase();
                        if lower.ends_with(".json")
                            || lower == "extra_info"
                            || lower.contains("json")
                        {
                            if let Some(v) = read_save_json(entry) {
                                display_name = display_name.or_else(|| json_save_name(&v));
                                play_time = play_time.or_else(|| json_playtime(&v));
                            }
                        }
                    }
                }
            }
        }
    }

    // Fallback label from filename
    if display_name.is_none() {
        let id = slot_id_from_filename(name);
        display_name = Some(human_slot_label(&id));
    }

    (display_name, play_time, screenshot)
}

fn json_save_name(v: &serde_json::Value) -> Option<String> {
    v.get("_save_name")
        .or_else(|| v.get("save_name"))
        .or_else(|| v.get("name"))
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
}

fn json_playtime(v: &serde_json::Value) -> Option<i64> {
    for key in ["_game_runtime", "playtime", "play_time", "runtime"] {
        if let Some(n) = v.get(key).and_then(|x| x.as_f64()) {
            return Some(n.round() as i64);
        }
        if let Some(n) = v.get(key).and_then(|x| x.as_i64()) {
            return Some(n);
        }
    }
    None
}

fn human_slot_label(slot_id: &str) -> String {
    let lower = slot_id.to_ascii_lowercase();
    if lower.starts_with("auto") {
        return format!("Autosave ({slot_id})");
    }
    if lower.starts_with("quick") {
        return format!("Quicksave ({slot_id})");
    }
    // page-slot like 1-1
    let parts: Vec<&str> = slot_id.split('-').collect();
    if parts.len() == 2 && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        return format!("Slot {} · Page {}", parts[1], parts[0]);
    }
    slot_id.to_string()
}

fn extract_screenshot(
    archive: &mut ZipArchive<std::fs::File>,
    app_data: &Path,
    game_id: &str,
    save_name: &str,
) -> Option<String> {
    let names: Vec<String> = (0..archive.len())
        .filter_map(|i| {
            archive
                .by_index(i)
                .ok()
                .and_then(|e| e.name().ok().map(|n| n.into_owned()))
        })
        .collect();
    let shot_name = names.iter().find(|n| {
        let l = n.to_ascii_lowercase();
        l.ends_with("screenshot.png") || l == "screenshot.png" || l.ends_with("/screenshot.png")
    })?;

    let bytes = crate::scanner::read_capped(archive.by_name(shot_name).ok()?, MAX_THUMBNAIL)?;
    if bytes.is_empty() {
        return None;
    }

    let dir = app_data.join("save_thumbs").join(game_id);
    let thumbs = GameFiles::default().and(&dir);
    thumbs.create_dir_all(&dir).ok()?;
    let safe: String = save_name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let out = dir.join(format!("{safe}.png"));
    thumbs.write(&out, &bytes).ok()?;
    Some(out.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use flate2::{write::ZlibEncoder, Compression};
    use std::io::Write;

    #[test]
    fn test_parse_config_save_directory() {
        let content = r#"
## Options
define config.name = _("Paths Not Taken")
define gui.show_name = True
define config.version = "1.0"
define config.save_directory = "PathsNotTaken-1234567890"
"#;
        assert_eq!(
            parse_config_save_directory(content),
            Some("PathsNotTaken-1234567890".to_string())
        );
    }

    #[test]
    fn test_slot_id_from_filename_lt1() {
        assert_eq!(slot_id_from_filename("1-1-LT1.save"), "1-1");
        assert_eq!(slot_id_from_filename("auto-1-LT1.save"), "auto-1");
        assert_eq!(slot_id_from_filename("1-2.save"), "1-2");
    }

    #[test]
    fn restores_native_bundle_save_using_archived_options_after_live_slot_is_removed() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_path = temp.path().join("Example.app");
        let scripts = game_path.join("Contents/Resources/autorun/game");
        fs::create_dir_all(&scripts).unwrap();

        // Pickled (metadata, statements) with a Ren'Py AST Define node for the config store.
        let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(b"\x80\x02N]crenpy.ast\nDefine\n)\x81}(Vstore\nVstore.config\nVvarname\nVsave_directory\nVcode\nV\"Example-12345\"\nuba\x86.")
            .unwrap();
        let compiled = encoder.finish().unwrap();
        super::super::music::tests::write_rpa(
            &scripts.join("archive.rpa"),
            "RPA-3.0",
            0x42424242,
            &[("options.rpyc", &compiled)],
        );

        let game_id = "example";
        let sandbox = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();
        let renpy_root = sandbox_renpy_saves_root(HOST_RENPY_OS, &sandbox);
        let save_dir = renpy_root.join("Example-12345");
        fs::create_dir_all(&save_dir).unwrap();
        let slot = save_dir.join("auto-1-LT1.save");
        fs::write(&slot, b"original save").unwrap();
        let backup_dir = crate::saves::game_backup_dir(&app_data, game_id);
        let backup = crate::saves::backup_save(&GameFiles::default().and(temp.path()), &slot, &backup_dir).unwrap();
        fs::remove_file(&slot).unwrap();

        let destination = crate::saves::get_save_dir_for_game(
            &game_path,
            &crate::engine::Engine::RenPy,
            true,
            Some(&app_data),
            game_id,
        );
        assert_eq!(destination, save_dir);
        crate::saves::restore_save(&GameFiles::default().and(temp.path()), &backup, &destination).unwrap();
        assert_eq!(fs::read(slot).unwrap(), b"original save");
        assert!(!renpy_root.join("Example.app").exists());
    }

    #[test]
    fn two_titles_keep_host_saves_separate_for_listing_export_and_sync() {
        let temp = tempfile::tempdir().unwrap();
        let host = temp.path().join("host");
        let app_data = temp.path().join("app_data");
        let renpy_root = renpy_saves_root(HOST_RENPY_OS, &host, None);

        for (name, slot_file) in [
            ("Star", "1-1.save"),
            ("Starfall", "2-1.save"),
            ("game_install", "3-1.save"),
        ] {
            let dir = renpy_root.join(name);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(slot_file), name).unwrap();
        }

        for (name, slot_file) in [("Star", "1-1.save"), ("Starfall", "2-1.save")] {
            let game_path = temp.path().join(name);
            let ctx = SaveCtx {
                game_id: name,
                game_path: &game_path,
                sandboxed: false,
                app_data: Some(&app_data),
            };
            let dirs = candidate_dirs_with_host_root(&ctx, Some(&renpy_root));
            let files = GameFiles::default().and(temp.path());
            let slots = list_slots_in_dirs(&ctx, &dirs);
            assert_eq!(slots.len(), 1);
            assert_eq!(slots[0].slot_name, slot_file);

            let export = temp.path().join(format!("{name}.zip"));
            crate::saves::export_game_progress(&app_data, name, name, "renpy", false, &crate::saves::Places::at("renpy", files.clone(), dirs.clone()), &export).unwrap();
            let archive = ZipArchive::new(fs::File::open(export).unwrap()).unwrap();
            let exported_slots: Vec<String> = archive
                .file_names()
                .filter_map(|name| name.ok().map(|n| n.into_owned()))
                .filter(|name| name.ends_with(".save"))
                .collect();
            assert_eq!(exported_slots, [format!("live_saves/0/{slot_file}")]);

            let remote = crate::saves::spark_sync::resolve_spark_game_saves_dir(&temp.path().join("spark"), name, &[]);
            crate::saves::spark_sync::sync_with_spark(&files, &dirs[0], &remote).unwrap();
            let synced = list_saves_in_dir(&files, &remote);
            assert_eq!(synced.len(), 1);
            assert_eq!(synced[0].name, slot_file);
        }
    }

    #[test]
    fn renpy_save_roots_follow_each_platform() {
        let home = Path::new("/h");
        let appdata = Path::new("/h/AppData/Roaming");
        assert_eq!(renpy_saves_root(RenpyOs::Mac, home, Some(appdata)), home.join("Library/RenPy"));
        assert_eq!(renpy_saves_root(RenpyOs::Windows, home, Some(appdata)), appdata.join("RenPy"));
        assert_eq!(renpy_saves_root(RenpyOs::Windows, home, None), home.join("RenPy"));
        assert_eq!(renpy_saves_root(RenpyOs::Other, home, Some(appdata)), home.join(".renpy"));

        // Sandboxed games see HOME = <root>/home and APPDATA = <root>/xdg-config.
        let root = Path::new("/sb/game");
        assert_eq!(sandbox_renpy_saves_root(RenpyOs::Mac, root), root.join("home/Library/RenPy"));
        assert_eq!(sandbox_renpy_saves_root(RenpyOs::Windows, root), root.join("xdg-config/RenPy"));
        assert_eq!(sandbox_renpy_saves_root(RenpyOs::Other, root), root.join("home/.renpy"));
        let env = sandbox::launch_env(root);
        let get = |k: &str| env.iter().find(|(name, _)| name == k).map(|(_, v)| PathBuf::from(v));
        assert_eq!(get("HOME"), Some(root.join("home")));
        assert_eq!(get("APPDATA"), Some(root.join("xdg-config")));
    }

    #[test]
    fn historical_snapshots_are_not_live_slots() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        for name in ["persistent", "persistent.conflict_local_123", "persistent.conflict_spark_456",
                     "1-1-LT1.save", "auto-1-LT1.save.conflict_local_123"] {
            fs::write(dir.join(name), b"test").unwrap();
        }
        let ctx = SaveCtx { game_id: "qa", game_path: dir, sandboxed: false, app_data: None };
        let slots = list_slots_in_dirs(&ctx, &[dir.to_owned()]);
        assert_eq!(slots.len(), 2);
        assert!(slots.iter().any(|s| s.slot_name == "persistent"));
        assert!(slots.iter().any(|s| s.slot_name == "1-1-LT1.save"));
        assert_eq!(crate::saves::spark_sync::scan_spark_remote_slots(dir, "qa", None).len(), 2);
    }

    #[test]
    fn test_renpy_sandboxed_save_dirs_and_slots() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_dir = temp.path().join("MyRenpyGame");
        fs::create_dir_all(&game_dir).unwrap();

        let game_id = "renpy_sb_test";
        let root = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();

        // Create isolated RenPy folder under sandboxed home
        let renpy_root = sandbox_renpy_saves_root(HOST_RENPY_OS, &root).join("MyRenpyGame");

        fs::create_dir_all(&renpy_root).unwrap();
        let save_file = renpy_root.join("1-LT1.save");
        fs::write(&save_file, b"renpy_save_bytes").unwrap();

        let ctx = SaveCtx {
            game_id,
            game_path: &game_dir,
            sandboxed: true,
            app_data: Some(&app_data),
        };

        let dirs = candidate_dirs(&ctx);
        assert!(dirs.iter().any(|d| d == &renpy_root));

        let slots = list_slots(&ctx);
        assert!(!slots.is_empty());
        assert_eq!(slots[0].slot_name, "1-LT1.save");
    }
}
