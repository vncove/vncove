//! Managed Ren'Py SDK install roots under app data.
//!
//! Users can register folders manually or download a curated set of official
//! SDKs from renpy.org (host-runtime match for Windows builds / broken bundles).
#![allow(clippy::disallowed_methods, reason = "works on Ren’Py’s own SDKs, which games can only read")]

mod catalog;
mod download;

pub use catalog::{catalog_entries, catalog_versions, sdk_download, SdkCatalogEntry, SdkDownload, SdkTier};
pub use download::{download_sdk, DownloadProgress};

use serde::Serialize;
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize)]
pub struct RenpySdk {
    pub id: String,
    pub label: String,
    pub path: String,
    /// From the SDK's own files, or else from a folder name like `renpy-x.y.z` or `x.y.z`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

pub fn sdks_root(app_data: &Path) -> PathBuf {
    app_data.join("renpy_sdks")
}

pub fn parse_version_label(name: &str) -> Option<String> {
    let n = name.trim().trim_start_matches("renpy-").trim_end_matches("-sdk");
    let parts: Vec<&str> = n.split('.').collect();
    if parts.len() >= 2 && parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) {
        // x.y or x.y.z
        if parts.len() <= 4 {
            return Some(n.to_string());
        }
    }
    // folder might be full "8.5.3"
    if n.chars().all(|c| c.is_ascii_digit() || c == '.') && n.contains('.') {
        return Some(n.to_string());
    }
    None
}

/// Register an external Ren'Py SDK folder (expects renpy.sh / renpy.exe / renpy.app).
/// Check a folder is a usable SDK before anything is copied or confirmed.
pub fn validate_sdk_source(source_path: &Path) -> Result<(), String> {
    if !source_path.is_dir() || find_launcher(source_path).is_none()
        || !source_path.join("renpy").is_dir() || !source_path.join("renpy.py").is_file()
    {
        return Err("Choose the Ren’Py SDK folder containing renpy.py, the renpy directory and a launcher for this platform.".into());
    }
    Ok(())
}

pub fn register_sdk(app_data: &Path, source_path: &Path) -> Result<RenpySdk, String> {
    validate_sdk_source(source_path)?;
    let root = sdks_root(app_data);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    let name = source_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "renpy".into());
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let dest = unique_dir(&root, safe.trim_start_matches('.'));

    copy_dir_recursive(source_path, &dest)?;
    Ok(sdk_from_path(&dest))
}

pub(crate) fn sdk_from_path(p: &Path) -> RenpySdk {
    let name = p
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "renpy".into());
    // A folder can have any name.
    let version = crate::cores::renpy::sdk_version(p).or_else(|| parse_version_label(&name));
    let label = version
        .as_ref()
        .map(|v| format!("Ren’Py {v}"))
        .unwrap_or_else(|| name.clone());
    RenpySdk {
        id: name,
        label,
        path: p.to_string_lossy().into_owned(),
        version,
    }
}

/// Remove a registered SDK by folder id (must live under app-data/renpy_sdks).
pub fn remove_sdk(app_data: &Path, sdk_id: &str) -> Result<(), String> {
    if sdk_id.is_empty() || sdk_id.contains('/') || sdk_id.contains('\\') || sdk_id == "." || sdk_id == ".." {
        return Err("Invalid SDK id".into());
    }
    let root = sdks_root(app_data)
        .canonicalize()
        .map_err(|e| format!("SDK root not ready: {e}"))?;
    let dest = root.join(sdk_id);
    let canon = dest
        .canonicalize()
        .map_err(|_| "SDK not found".to_string())?;
    if canon.parent() != Some(root.as_path()) || dest.is_symlink() {
        return Err("Invalid SDK path".into());
    }
    if !canon.is_dir() {
        return Err("SDK not found".into());
    }
    fs::remove_dir_all(&canon).map_err(|e| e.to_string())
}

/// List registered SDKs under app-data/renpy_sdks.
pub fn list_sdks(app_data: &Path) -> Vec<RenpySdk> {
    let root = sdks_root(app_data);
    let mut out = Vec::new();
    if !root.exists() {
        return out;
    }
    if let Ok(rd) = fs::read_dir(root) {
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            // Skip incomplete downloads
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            if find_launcher(&p).is_some() {
                out.push(sdk_from_path(&p));
            }
        }
    }
    out.sort_by(|a, b| {
        // Prefer version-aware sort: higher first when both parse
        match (&a.version, &b.version) {
            (Some(va), Some(vb)) => cmp_version_desc(va, vb).then_with(|| a.label.cmp(&b.label)),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            _ => a.label.cmp(&b.label),
        }
    });
    out
}

fn cmp_version_desc(a: &str, b: &str) -> std::cmp::Ordering {
    let pa = parse_nums(a);
    let pb = parse_nums(b);
    pb.cmp(&pa)
}

fn parse_nums(v: &str) -> Vec<u32> {
    v.split('.')
        .filter_map(|p| p.parse::<u32>().ok())
        .collect()
}

pub fn find_launcher(sdk_path: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        // renpy.app bundle
        let app = sdk_path.join("renpy.app");
        if app.exists() {
            return Some(app);
        }
        for entry in WalkDir::new(sdk_path).max_depth(2).into_iter().filter_map(|e| e.ok()) {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) == Some("app") && !crate::game_files::is_mac_leftover(p) {
                return Some(p.to_path_buf());
            }
        }
        let sh = sdk_path.join("renpy.sh");
        if sh.exists() {
            return Some(sh);
        }
    }
    #[cfg(target_os = "windows")]
    {
        let exe = sdk_path.join("renpy.exe");
        if exe.exists() {
            return Some(exe);
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let sh = sdk_path.join("renpy.sh");
        if sh.exists() {
            return Some(sh);
        }
    }
    None
}

fn unique_dir(root: &Path, base: &str) -> PathBuf {
    let candidate = root.join(base);
    if !candidate.exists() {
        return candidate;
    }
    for i in 2..1000 {
        let c = root.join(format!("{base}-{i}"));
        if !c.exists() {
            return c;
        }
    }
    root.join(format!(
        "{base}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    ))
}

/// Copy a link as a link if it stays within `source`, as the ones inside a Mac app do. Copying
/// what any other link leads to would put a private file where the game can read it.
fn copy_inner_link(source: &Path, link: &Path, target: &Path) -> Result<(), String> {
    let refuse = || format!(
        "{} is a link to another place. Replace it with the real file or folder, then try again.",
        link.display()
    );
    let leads_to = fs::read_link(link).map_err(|e| e.to_string())?;
    let real = link.canonicalize().map_err(|_| refuse())?;
    // `../Title/x` ends up inside too, but in the copy it would lead to another folder.
    let mut depth = link.strip_prefix(source).map_err(|e| e.to_string())?.components().count() - 1;
    for part in leads_to.components() {
        depth = match part {
            Component::Normal(_) => depth + 1,
            Component::ParentDir => depth.checked_sub(1).ok_or_else(refuse)?,
            Component::CurDir => depth,
            Component::RootDir | Component::Prefix(_) => return Err(refuse()),
        };
    }
    if !real.starts_with(source) {
        return Err(refuse());
    }
    #[cfg(unix)]
    return std::os::unix::fs::symlink(&leads_to, target).map_err(|e| e.to_string());
    // Making a link on Windows takes rights most accounts don't have.
    #[cfg(not(unix))]
    if real.is_file() {
        fs::copy(&real, target).map(drop).map_err(|e| e.to_string())
    } else {
        Err(refuse())
    }
}

pub(crate) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    let parent = dst.parent().ok_or("Missing destination folder")?;
    let source = src.canonicalize().map_err(|e| e.to_string())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    if parent.canonicalize().map_err(|e| e.to_string())?.starts_with(&source) {
        return Err("Choose a destination outside the source folder.".into());
    }
    if dst.exists() {
        return Err("The destination folder already exists.".into());
    }
    // Publish only complete copies. A failed traversal or copy drops the staging folder.
    let staging = tempfile::tempdir_in(parent).map_err(|e| e.to_string())?;
    for entry in WalkDir::new(&source) {
        let entry = entry.map_err(|e| format!("Cannot read source folder: {e}"))?;
        let path = entry.path();
        let rel = path.strip_prefix(&source).map_err(|e| e.to_string())?;
        let target = staging.path().join(rel);
        if entry.path_is_symlink() {
            copy_inner_link(&source, path, &target)?;
            continue;
        }
        let metadata = path.metadata().map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
        if metadata.is_dir() {
            fs::create_dir_all(&target).map_err(|e| e.to_string())?;
        } else if metadata.is_file() {
            fs::copy(path, &target).map_err(|e| format!("Cannot copy {}: {e}", path.display()))?;
            // Continue and sync go by the date of a save, which only some systems copy along.
            if let Ok((copy, date)) = fs::File::options().append(true).open(&target).and_then(|copy| Ok((copy, metadata.modified()?))) {
                let _ = copy.set_modified(date);
            }
        }
    }
    fs::rename(staging.path(), dst).map_err(|e| e.to_string())
}

#[cfg(test)]
mod registration_tests {
    use super::*;

    #[test]
    fn reject_unrelated_folders_before_copy_and_keep_original_on_removal() {
        let source = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        fs::write(source.path().join("note.txt"), "keep").unwrap();
        assert!(register_sdk(data.path(), source.path()).is_err());
        assert!(!sdks_root(data.path()).exists());
        fs::write(source.path().join("renpy.py"), "").unwrap();
        fs::create_dir(source.path().join("renpy")).unwrap();
        fs::write(source.path().join(if cfg!(windows) { "renpy.exe" } else { "renpy.sh" }), "").unwrap();
        let sdk = register_sdk(data.path(), source.path()).unwrap();
        assert_eq!(list_sdks(data.path()).len(), 1);
        remove_sdk(data.path(), &sdk.id).unwrap();
        assert_eq!(fs::read_to_string(source.path().join("note.txt")).unwrap(), "keep");
    }

    #[test]
    #[cfg(target_os = "macos")]
    fn a_file_macos_leaves_beside_the_launcher_is_not_the_launcher() {
        let sdk = tempfile::tempdir().unwrap();
        for file in ["._renpy.app", "renpy.sh"] {
            fs::write(sdk.path().join(file), "").unwrap();
        }
        assert_eq!(find_launcher(sdk.path()), Some(sdk.path().join("renpy.sh")));
    }

    #[test]
    fn reject_recursive_and_missing_sources_without_partial_copies() {
        let temp = tempfile::tempdir().unwrap();
        let dst = temp.path().join("copy");
        assert!(copy_dir_recursive(temp.path(), &dst).is_err());
        assert!(copy_dir_recursive(&temp.path().join("missing"), &dst).is_err());
        assert!(!dst.exists());
    }

    /// A renamed folder doesn't say which Ren'Py it holds, or says it wrong.
    #[test]
    fn an_sdk_tells_its_own_version() {
        let from_init = "vc_version = 1292\nversion_tuple = (7, 4, 2, vc_version)\n";
        // Ren'Py 7.5 and 8.0 share this file.
        let both = "if PY2:\n    version_tuple = (7, 5, 1, vc_version)\nelse:\n    version_tuple = (8, 0, 1, vc_version)\n";
        // And so do 7.6.0 and 8.1.0.
        let tuples = "if PY2:\n    version_tuple = VersionTuple(7, 6, 0, vc_version)\nelse:\n    version_tuple = VersionTuple(8, 1, 0, vc_version)\n";
        for (name, file, text, lib, version) in [
            ("my engine", "renpy/vc_version.py", "version = '8.3.7.25031702'", "py3-linux-x86_64", Some("8.3.7")),
            ("renpy-8.5.3-sdk", "renpy/vc_version.py", "version = u'7.8.3.24111502'", "py2-linux-x86_64", Some("7.8.3")),
            ("old", "renpy/__init__.py", from_init, "linux-x86_64", Some("7.4.2")),
            ("two", "renpy/__init__.py", both, "py2-linux-x86_64", Some("7.5.1")),
            ("two", "renpy/__init__.py", both, "py3-linux-x86_64", Some("8.0.1")),
            ("renpy-8.1.3-sdk", "renpy/__init__.py", "", "py3-linux-x86_64", Some("8.1.3")),
            ("three", "renpy/__init__.py", tuples, "py2-linux-x86_64", Some("7.6.0")),
            ("three", "renpy/__init__.py", tuples, "py3-linux-x86_64", Some("8.1.0")),
            ("mystery", "renpy/__init__.py", "version_tuple = (7, evil(), 5, vc_version)", "", None),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let sdk = temp.path().join(name);
            fs::create_dir_all(sdk.join("lib").join(lib)).unwrap();
            fs::create_dir_all(sdk.join("renpy")).unwrap();
            fs::write(sdk.join("renpy/vc_version.py"), "vc_version = 1292").unwrap();
            fs::write(sdk.join(file), text).unwrap();
            let found = sdk_from_path(&sdk);
            assert_eq!(found.version.as_deref(), version, "{name}");
            assert_eq!(found.label, version.map_or(name.to_string(), |v| format!("Ren’Py {v}")));
        }
    }

    /// Copying what a link leads to would put a private file where the game can read it.
    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_folder_is_never_copied() {
        use std::os::unix::fs::symlink;
        let outside = tempfile::tempdir().unwrap();
        let key = outside.path().join("id_ed25519");
        fs::write(&key, "private").unwrap();
        let root = tempfile::tempdir().unwrap();
        for target in [key.clone(), outside.path().to_path_buf(), "../../back/game".into()] {
            let parent = tempfile::tempdir().unwrap();
            let src = parent.path().join("back");
            fs::create_dir_all(src.join("game")).unwrap();
            symlink(&target, src.join("game/notes")).unwrap();
            let why = copy_dir_recursive(&src, &root.path().join("copy")).unwrap_err();
            assert!(why.contains("notes"), "{why}");
            assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
        }
    }

    /// Mac apps hold links to their own frameworks.
    #[cfg(unix)]
    #[test]
    fn links_within_the_folder_stay_links() {
        use std::os::unix::fs::symlink;
        let src = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(src.path().join("Versions/A")).unwrap();
        fs::write(src.path().join("Versions/A/Engine"), "engine").unwrap();
        symlink("A", src.path().join("Versions/Current")).unwrap();
        symlink("Versions/Current/Engine", src.path().join("Engine")).unwrap();
        let copy = root.path().join("copy");
        copy_dir_recursive(src.path(), &copy).unwrap();
        assert_eq!(fs::read_link(copy.join("Versions/Current")).unwrap(), Path::new("A"));
        assert_eq!(fs::read_to_string(copy.join("Engine")).unwrap(), "engine");
    }

    #[cfg(unix)]
    #[test]
    fn broken_entry_aborts_the_whole_copy() {
        let src = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("missing", src.path().join("broken")).unwrap();
        assert!(copy_dir_recursive(src.path(), &root.path().join("copy")).is_err());
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }
}
