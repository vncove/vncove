//! Portable archives carry slots and where in the title they belong, never a folder of this computer.
use super::storage::*;
use super::*;
use crate::cores::EngineCore;
use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io::{Read, Write};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

#[derive(Debug, Serialize, Deserialize)]
pub struct ProgressManifest {
    pub version: u32,
    pub game_id: String,
    pub title: String,
    pub engine: String,
    pub exported_at: String,
    #[serde(default)]
    pub slot_count: usize,
    /// Where each file belongs, by its name in the archive.
    #[serde(default)]
    pub origins: BTreeMap<String, Place>,
}

/// The list in an archive may have two folder paths for each save.
const MAX_MANIFEST: u64 = 32 * 1024 * 1024;

/// Whether a save file, by its name, may travel in a progress archive.
pub(super) fn is_portable(core: &dyn EngineCore, name: &str) -> bool {
    is_data(name) && core.holds_progress(name)
}

/// An archive can come from anyone, so nothing that an engine or the system would run as a program
/// is let in as a save.
fn is_data(name: &str) -> bool {
    const PROGRAMS: &[&str] = &[
        "action", "app", "appimage", "applescript", "appref-ms", "asar", "bash", "bat", "cjs", "class", "cmd", "command", "com",
        "cpl", "cs", "csh", "desktop", "dll", "dylib", "exe", "fish", "gadget", "gd", "gdc", "gdextension", "hta", "htm", "html",
        "inf", "jar", "js", "jse", "ks", "lnk", "lua", "mjs", "mobileconfig", "msc", "msh", "msi", "msix", "msp", "mst", "node",
        "nw", "ocx", "osax", "pck", "php", "pif", "pkg", "pl", "plist", "plugin", "ps1", "ps1xml", "psd1", "psm1", "py", "pyc", "pyd",
        "pyo", "pyw", "pyz", "rb", "reg", "rpa", "rpy", "rpyb", "rpyc", "rpym", "rpymc", "scf", "scn", "scpt", "scptd", "scr",
        "sct", "service", "settingcontent-ms", "sh", "shb", "so", "svg", "swf", "sys", "terminal", "tjs", "tool", "tres", "tscn",
        "url", "vb", "vbe", "vbs", "wasm", "webloc", "workflow", "ws", "wsc", "wsf", "wsh", "xbap", "xhtml", "xp3", "xpc", "zsh",
    ];
    let lower = name.to_ascii_lowercase();
    let kind = lower.rsplit('.').next().unwrap_or_default();
    !name.starts_with('.')
        && !name.contains(".conflict_")
        && !name.contains(['/', '\\', ':', '\0'])
        && crate::scanner::windows_keeps_name(name)
        && !PROGRAMS.contains(&kind)
}

/// A save that a sandboxed game keeps where VNCove doesn't know it does.
fn is_stray_save(core: &dyn EngineCore, name: &str) -> bool {
    is_data(name) && (core.is_slot_file(name) || (name.starts_with("save") && name.ends_with(".dat")))
}

/// Whether an archive may have a file of this name for this place. A sandbox also holds settings of
/// the system, and a game runs from its own folder.
fn may_travel(core: &dyn EngineCore, name: &str, in_sandbox: bool, place: Option<&Place>) -> bool {
    match place {
        Some(Place::Left(_)) => is_data(name) && super::likely::is_named_like_one(name),
        Some(Place::Sandbox(_)) => is_stray_save(core, name),
        _ if in_sandbox => is_stray_save(core, name),
        _ => is_portable(core, name),
    }
}

fn add_file(files: &GameFiles, zip: &mut ZipWriter<File>, path: &Path, name: &str) -> Result<u64, String> {
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    zip.start_file(name, options).map_err(|e| e.to_string())?;
    let mut src = files.open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    std::io::copy(&mut src, zip).map_err(|e| e.to_string())
}

/// A name that an import accepts. Where the save belongs is in the manifest.
fn plain_entry(name: String, number: usize) -> String {
    if !name.contains(['\\', ':', '\0']) {
        return name;
    }
    let (folder, file) = name.rsplit_once('/').unwrap_or(("", &name));
    let top = folder.split('/').take(if folder.starts_with("live_saves/") { 2 } else { 1 }).collect::<Vec<_>>().join("/");
    format!("{top}/_{number}/{file}")
}

pub fn export_game_progress(
    app_data: &Path,
    game_id: &str,
    title: &str,
    engine: &str,
    sandboxed: bool,
    places: &Places,
    dest_zip: &Path,
) -> Result<usize, String> {
    let dir = dest_zip.parent().ok_or("Choose a destination folder.")?;
    let chosen = GameFiles::default().and(dir);
    chosen.create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = chosen.stage(dest_zip, |_| Ok(())).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(tmp.as_file().try_clone().map_err(|e| e.to_string())?);
    let mut seen = HashSet::new();
    let core = crate::cores::get_by_str(engine);
    let backup = game_backup_dir(app_data, game_id);
    let sandbox = sandbox::sandbox_root(app_data, game_id);
    let files = places.files.clone().and_all(GameFiles::sandbox(app_data, game_id)).and(&backup);
    let failed = |dir: &Path, e: std::io::Error| format!("{}: {e}", dir.display());

    let mut entries: Vec<(PathBuf, String, Option<Place>)> = Vec::new();
    for kept in files.items(&backup).into_iter().filter(|item| item.is_file()) {
        let Ok(name) = backed_up_name(&kept.path()) else { continue };
        let place = places.origin_of(&kept.path()).ok().and_then(|save| places.place(&save));
        let place = backup_origin(&kept.path()).and_then(|origin| origin.place).or(place);
        if may_travel(core, &name, false, place.as_ref()) {
            let file = kept.name();
            let prefix = file.split_once('_').map_or("backup", |(prefix, _)| prefix);
            entries.push((kept.path(), format!("backups/{prefix}_{name}"), place));
        }
    }
    for (index, dir) in places.dirs.iter().enumerate() {
        for save in places.saves_in(dir).map_err(|e| failed(dir, e))? {
            if is_portable(core, file_name(&save)?) {
                let path = dir.join(&save);
                entries.push((path.clone(), format!("live_saves/{index}/{}", save.to_string_lossy()), places.place(&path)));
            }
        }
    }
    if sandboxed {
        for save in find_saves(&files, &sandbox, |_| true).map_err(|e| failed(&sandbox, e))? {
            if save.to_str().is_some() && is_stray_save(core, file_name(&save)?) {
                let path = sandbox.join(&save);
                entries.push((path.clone(), format!("sandbox/{}", save.to_string_lossy()), places.place(&path)));
            }
        }
    }
    let mut origins = BTreeMap::new();
    let mut size = 0;
    for (path, name, place) in entries {
        let absolute = files.real(&path).map_err(|e| e.to_string())?;
        if chosen.real(dest_zip).ok().as_ref() == Some(&absolute) {
            return Err("Choose a ZIP file outside your existing saves.".into());
        }
        if seen.insert(absolute) {
            let name = if cfg!(windows) { name.replace('\\', "/") } else { name };
            let name = plain_entry(name, seen.len());
            size += add_file(&files, &mut zip, &path, &name)?;
            origins.extend(place.map(|place| (name, place)));
        }
    }
    if seen.is_empty() {
        return Err("No saves or backups were found to export.".into());
    }
    let manifest = ProgressManifest {
        version: 1,
        game_id: game_id.into(),
        title: title.into(),
        engine: engine.into(),
        exported_at: Utc::now().to_rfc3339(),
        slot_count: seen.len(),
        origins,
    };
    zip.start_file("manifest.json", SimpleFileOptions::default())
        .map_err(|e| e.to_string())?;
    zip.write_all(&serde_json::to_vec(&manifest).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    zip.finish()
        .map_err(|e| e.to_string())?
        .sync_all()
        .map_err(|e| e.to_string())?;
    // The reader may delete the saves and rely on this file, so it has to pass every check of an import.
    let written = chosen.open(&tmp.path()).map_err(|e| e.to_string())?;
    let packed = written.metadata().map_err(|e| e.to_string())?.len();
    ZipArchive::new(written)
        .map_err(|e| e.to_string())
        .and_then(|mut archive| {
            check_manifest(&mut archive, game_id, title, engine)?;
            crate::scanner::UnpackBudget::new(packed, archive.len())?.spend(size)
        })
        .map_err(|_| "These saves are too many or too large for one archive that VNCove could import again. Nothing was exported.")?;
    tmp.persist(dest_zip).map_err(|e| e.to_string())?;
    Ok(seen.len())
}

fn check_manifest(
    archive: &mut ZipArchive<File>,
    id: &str,
    title: &str,
    engine: &str,
) -> Result<ProgressManifest, String> {
    let entry = archive
        .by_name("manifest.json")
        .map_err(|_| "This is not a VNCove progress archive.")?;
    let manifest: ProgressManifest = serde_json::from_reader(entry.take(MAX_MANIFEST))
        .map_err(|_| "The progress archive has an invalid manifest.")?;
    if manifest.version != 1 {
        return Err("Unsupported progress archive version.".into());
    }
    if !manifest.engine.eq_ignore_ascii_case(engine)
        || (manifest.game_id != id && !manifest.title.trim().eq_ignore_ascii_case(title.trim()))
    {
        return Err(format!(
            "This archive belongs to “{}” ({}), not “{}” ({}). No saves were changed.",
            manifest.title, manifest.engine, title, engine
        ));
    }
    Ok(manifest)
}

// All slots, including those from older sandbox archives, are staged as backups.
// Restoring is a separate, explicit decision, and paths from the ZIP never select a live folder.
pub fn import_game_progress(
    app_data: &Path,
    game_id: &str,
    title: &str,
    engine: &str,
    _sandboxed: bool,
    source_zip: &Path,
) -> Result<(), String> {
    let chosen = GameFiles::default().and(source_zip.parent().ok_or("Choose a progress archive.")?);
    let source = chosen.open(source_zip).map_err(|e| e.to_string())?;
    let size = source.metadata().map_err(|e| e.to_string())?.len();
    let mut archive = ZipArchive::new(source).map_err(|e| format!("Invalid or corrupt zip: {e}"))?;
    let manifest = check_manifest(&mut archive, game_id, title, engine)?;
    let mut budget = crate::scanner::UnpackBudget::new(size, archive.len())?;
    let core = crate::cores::get_by_str(engine);
    let backup_dir = game_backup_dir(app_data, game_id);
    let files = GameFiles::default().and(&backup_dir);
    // What this import has made, and what was there before.
    let mut created: Vec<(PathBuf, Option<Vec<u8>>)> = Vec::new();
    let mut add_all = || -> Result<(), String> {
        let mut compatible = false;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
            let raw = entry.name().map_err(|e| e.to_string())?.into_owned();
            if raw == "manifest.json" || entry.is_dir() {
                continue;
            }
            if raw.contains(['\\', ':', '\0'])
                || raw
                    .split('/')
                    .any(|p| p.is_empty() || p == ".." || p == ".")
            {
                return Err("Unsafe path in progress archive.".into());
            }
            let parts: Vec<_> = raw.split('/').collect();
            let name = match parts.as_slice() {
                ["live_saves", folder, .., name] if folder.parse::<usize>().is_ok() => *name,
                ["backups", name] => original_name(name)?,
                ["sandbox", .., name] => *name,
                _ => continue,
            };
            let place = manifest.origins.get(&raw).cloned();
            if !may_travel(core, name, parts[0] == "sandbox", place.as_ref()) {
                continue;
            }
            // The same bytes can belong in two places.
            let which = place.as_ref().map(|place| {
                use sha2::Digest;
                let text = serde_json::to_vec(place).unwrap_or_default();
                sha2::Sha256::digest(&text).iter().take(4).map(|b| format!("{b:02x}")).collect::<String>()
            });
            let (file, own) = name_backup(&format!("import-{:08x}{}", entry.crc32(), which.unwrap_or_default()), name);
            let dest = backup_dir.join(file);
            let tmp = stage(&files, budget.limit(&mut entry), &dest)?;
            budget.spend(tmp.as_file().metadata().map_err(|e| e.to_string())?.len())?;
            compatible = true;
            if files.exists(&dest) {
                if !same_file_contents(&files, &dest, &tmp.path())? {
                    return Err("A different backup already has this name. No saves were changed.".into());
                }
                continue;
            }
            // Noted first, so that no backup is there without it.
            let failed = |e: String| format!("Could not import {}: {e}", dest.display());
            if place.is_some() || own.is_some() {
                let before = origin_path(&dest).and_then(|note| files.read(&note).ok());
                created.push((note_origin(&files, &dest, &Origin { folder: None, place, name: own }).map_err(failed)?, before));
            }
            tmp.persist_noclobber(&dest).map_err(|e| failed(e.to_string()))?;
            created.push((dest, None));
        }
        if !compatible {
            return Err("No compatible saves or backups found in this archive.".into());
        }
        Ok(())
    };
    // Each save is put in place as it is read, since many of them can't all be held open.
    let done = add_all();
    if done.is_err() {
        for (path, before) in created {
            let _ = match before {
                Some(before) => files.write(&path, &before),
                None => files.remove_file(&path),
            };
        }
    }
    done
}
