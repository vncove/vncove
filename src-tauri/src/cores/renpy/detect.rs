use std::path::Path;

use crate::game_files::GameFiles;

fn walkdir_has_renpy_marker(files: &GameFiles, app: &Path) -> bool {
    let Ok(walk) = files.walk(app) else { return false };
    for entry in walk
        .max_depth(6)
        .into_iter()
        .filter_map(|e| e.ok())
        .take(400)
    {
        let p = entry.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name == "script.rpy"
            || name == "script.rpyc"
            || name.eq_ignore_ascii_case("renpy.sh")
            || (name == "renpy" && entry.file_type().is_dir())
            || p.extension().is_some_and(|e| e == "rpa")
        {
            return true;
        }
    }
    false
}

/// Higher scores beat placeholders (100).
pub fn score(path: &Path) -> i32 {
    let files = &GameFiles::title(path);
    if renpy_tree_score(files, path) > 0 {
        return 200;
    }

    // Path itself is a macOS app bundle (common when dropping a .app).
    if is_app_bundle(path) && renpy_app_score(files, path) > 0 {
        return 200;
    }

    for entry in files.items(path) {
        let p = entry.path();
        if p.extension().is_some_and(|ext| ext == "rpa") {
            return 200;
        }
        if is_app_bundle(&p) && renpy_app_score(files, &p) > 0 {
            return 200;
        }
    }
    for entry in files.items(&path.join("game")) {
        if entry.path().extension().is_some_and(|ext| ext == "rpa") {
            return 200;
        }
    }
    0
}

fn is_app_bundle(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "app")
        || path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.ends_with(".app"))
            .unwrap_or(false)
}

fn renpy_tree_score(files: &GameFiles, path: &Path) -> i32 {
    if files.exists(&path.join("game").join("script.rpyc"))
        || files.exists(&path.join("game").join("script.rpy"))
        || (files.is_dir(&path.join("renpy")) && files.is_dir(&path.join("game")))
        || files.exists(&path.join("renpy.sh"))
        || files.exists(&path.join("renpy.py"))
    {
        return 200;
    }
    0
}

fn renpy_app_score(files: &GameFiles, app: &Path) -> i32 {
    let resources_autorun = app.join("Contents").join("Resources").join("autorun");
    if files.is_dir(&resources_autorun.join("game"))
        || files.is_dir(&resources_autorun.join("renpy"))
        || renpy_tree_score(files, &resources_autorun) > 0
        || files.exists(&app.join("Contents").join("MacOS").join("librenpython.dylib"))
        || files.exists(&app.join("Contents").join("Resources").join("lib").join("python3.9"))
        || walkdir_has_renpy_marker(files, app)
    {
        return 200;
    }
    0
}

/// Score a zip solely from entry path strings (no extract) for import preview.
pub fn score_zip_entry(name: &str) -> i32 {
    let n = name.replace('\\', "/").to_ascii_lowercase();
    if n.contains("/renpy/")
        || n.starts_with("renpy/")
        || n.ends_with("/renpy.py")
        || n.ends_with("renpy.py")
        || n.ends_with("/renpy.sh")
        || n.ends_with("renpy.sh")
        || n.ends_with(".rpa")
        || n.ends_with("/script.rpy")
        || n.ends_with("/script.rpyc")
        || n.ends_with("script.rpy")
        || n.ends_with("script.rpyc")
        || n.ends_with("/options.rpy")
        || n.contains("librenpython")
        || n.contains("contents/resources/autorun")
    {
        return 200;
    }
    0
}
