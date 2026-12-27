//! Ren'Py project root resolution.
//!
//! A Ren'Py project typically has `game/` as the script directory.
//! `project_root` finds the directory containing `game/`.

use std::path::{Path, PathBuf};

use crate::cores::host;
use crate::game_files::GameFiles;

/// Every `game` folder in a title, the one it runs from first. Most titles have one. A Mac app can
/// also hold an older layout, or lie beside an empty `game` that only ever got some saves. A folder
/// that is a link is never one.
pub fn game_folders(install_path: &Path) -> Vec<PathBuf> {
    let files = GameFiles::title(install_path);
    let mut found = vec![install_path.join("game")];
    found.extend(files.items(install_path).iter().filter(|i| i.is_dir()).map(|i| i.path().join("game")));
    for app in host::find_app_bundles(install_path) {
        let resources = app.join("Contents").join("Resources");
        found.extend([resources.join("autorun").join("game"), resources.join("game")]);
    }
    let has_scripts = |dir: &PathBuf| {
        let is_script = |name: &str| [".rpy", ".rpyc", ".rpa"].iter().any(|kind| name.to_ascii_lowercase().ends_with(kind));
        files.items(dir).iter().any(|item| item.is_file() && is_script(&item.name()))
    };
    let mut seen = std::collections::HashSet::new();
    found.retain(|dir| files.is_dir(dir) && seen.insert(dir.clone()));
    let (mut runs, rest): (Vec<_>, Vec<_>) = found.into_iter().partition(has_scripts);
    runs.extend(rest);
    runs
}

/// Find the Ren'Py project root (the directory containing `game/`): the install itself, or a
/// folder inside it.
pub fn find_project_root(install_path: &Path) -> Result<PathBuf, String> {
    let folder = game_folders(install_path).into_iter().next();
    Ok(folder.as_deref().and_then(Path::parent).unwrap_or(install_path).to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cores::{self, SaveCtx};
    use std::fs;

    /// A Mac app can be the title itself, or be in the title's folder.
    #[test]
    fn a_mac_app_is_used_like_any_other_title() {
        for name in ["Title.app", "Title", "Title/Game.app"] {
            let temp = tempfile::tempdir().unwrap();
            let title = temp.path().join(name.split('/').next().unwrap());
            let root = if name == "Title" { title.clone() } else { temp.path().join(name).join("Contents/Resources/autorun") };
            let saves = root.join("game/saves");
            fs::create_dir_all(&saves).unwrap();
            fs::write(root.join("game/script.rpy"), "label start:\n    \"Hello\"\n").unwrap();
            fs::write(saves.join("1-1-LT1.save"), "save").unwrap();

            let core = cores::get_by_str("renpy");
            assert_eq!(find_project_root(&title), Ok(root.clone()), "{name}");
            assert_eq!(core.writable_dirs(&title), std::slice::from_ref(&saves), "{name}");
            for sandboxed in [true, false] {
                let ctx = SaveCtx { game_id: "g", game_path: &title, sandboxed, app_data: Some(temp.path()) };
                let slots = core.list_slots(&ctx);
                assert_eq!(slots.iter().map(|s| &*s.slot_name).collect::<Vec<_>>(), ["1-1-LT1.save"], "{name}");
            }
            super::super::translate::write::apply(&title, "ja", &[("Hello".into(), "やあ".into())]).unwrap();

            // Ren'Py's own log there is no reason to ask again before a launch.
            let log = root.join("log.txt");
            let log = log.strip_prefix(&title).unwrap().to_str().unwrap().replace('\\', "/");
            assert!(core.changes_while_playing(&log), "{log}");
        }
    }
}
