//! Ren'Py font injection: copy face files + bootstrap init script.
//!
//! `apply_fonts` copies user-selected font files into `game/` and writes
//! `00shelf_fonts.rpy` to override gui font settings at init.
//! `disable_fonts` removes the injected files via a manifest.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use crate::cores::FontCtx;
use crate::game_files::GameFiles;

/// Resolve common clean system font files for one-click readability presets.
#[allow(clippy::disallowed_methods, reason = "the system's own fonts")]
pub fn get_preset_path(preset_id: &str) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        match preset_id {
            "sans" => {
                let candidates = [
                    Path::new("/System/Library/Fonts/Supplemental/Arial.ttf"),
                    Path::new("/Library/Fonts/Arial.ttf"),
                    Path::new("/System/Library/Fonts/Helvetica.ttc"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            "serif" => {
                let candidates = [
                    Path::new("/System/Library/Fonts/Supplemental/Georgia.ttf"),
                    Path::new("/Library/Fonts/Georgia.ttf"),
                    Path::new("/System/Library/Fonts/Supplemental/Times New Roman.ttf"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            "cjk" => {
                let candidates = [
                    Path::new("/System/Library/Fonts/Hiragino Sans GB.ttc"),
                    Path::new("/System/Library/Fonts/Supplemental/Songti.ttc"),
                    Path::new("/System/Library/Fonts/PingFang.ttc"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            _ => None,
        }
    }
    #[cfg(target_os = "windows")]
    {
        match preset_id {
            "sans" => {
                let candidates = [
                    Path::new("C:\\Windows\\Fonts\\segoeui.ttf"),
                    Path::new("C:\\Windows\\Fonts\\arial.ttf"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            "serif" => {
                let candidates = [
                    Path::new("C:\\Windows\\Fonts\\georgia.ttf"),
                    Path::new("C:\\Windows\\Fonts\\times.ttf"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            "cjk" => {
                let candidates = [
                    Path::new("C:\\Windows\\Fonts\\meiryo.ttc"),
                    Path::new("C:\\Windows\\Fonts\\msmincho.ttc"),
                    Path::new("C:\\Windows\\Fonts\\msgothic.ttc"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            _ => None,
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        match preset_id {
            "sans" => {
                let candidates = [
                    Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
                    Path::new("/usr/share/fonts/opentype/noto/NotoSans-Regular.ttf"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            "serif" => {
                let candidates = [
                    Path::new("/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf"),
                    Path::new("/usr/share/fonts/opentype/noto/NotoSerif-Regular.ttf"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            "cjk" => {
                let candidates = [
                    Path::new("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"),
                ];
                candidates.iter().find(|p| p.exists()).map(|p| p.to_path_buf())
            }
            _ => None,
        }
    }
}

const BOOTSTRAP_NAME: &str = "00shelf_fonts.rpy";
const MANIFEST_NAME: &str = ".shelf_fonts_manifest.json";

/// Files installed by apply_fonts, stored so disable_fonts can clean up.
#[derive(Debug, Serialize, Deserialize)]
struct FontManifest {
    files: Vec<String>,
}

/// A plain name of a font file, with no folder in it.
pub(super) fn is_font_name(name: &str) -> bool {
    !name.contains(['/', '\\', ':'])
        && name.rsplit_once('.').is_some_and(|(_, e)| ["ttf", "otf", "ttc", "otc"].iter().any(|f| e.eq_ignore_ascii_case(f)))
}

/// Copy font files into the game directory and write the bootstrap script.
pub fn apply(ctx: &FontCtx<'_>) -> Result<(), String> {
    if ctx.font_paths.is_empty() {
        return Err("No font files provided.".into());
    }
    let files = GameFiles::title(ctx.game_path);
    let game_dir = ctx.project_root.join("game");
    if !files.is_dir(&game_dir) {
        return Err(format!(
            "game/ directory not found under {}",
            ctx.project_root.display()
        ));
    }

    let mut installed: Vec<String> = Vec::new();

    // Copy each font file into game/
    let mut font_filenames: Vec<String> = Vec::new();
    for src in ctx.font_paths {
        let fname = src
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("Bad font path: {}", src.display()))?;
        if !is_font_name(fname) {
            return Err(format!("“{fname}” isn’t a font file."));
        }
        let dest = game_dir.join(fname);
        #[allow(clippy::disallowed_methods, reason = "a font the reader picked")]
        let font = std::fs::read(src).map_err(|e| format!("Failed to read font {fname}: {e}"))?;
        files.write(&dest, &font).map_err(|e| format!("Failed to copy font {}: {e}", fname))?;
        font_filenames.push(fname.to_string());
        installed.push(fname.to_string());
    }

    // Use the first font as the primary face
    let primary = &font_filenames[0];

    // Write the bootstrap Ren'Py script
    let bootstrap = format!(
        r#"# VNCove — custom font injection (auto-generated, safe to delete)
init -1 python:
    gui.text_font = "{primary}"
    gui.name_font = "{primary}"
    gui.interface_font = "{primary}"
"#
    );
    let rpy_path = game_dir.join(BOOTSTRAP_NAME);
    files
        .write(&rpy_path, bootstrap.as_bytes())
        .map_err(|e| format!("Failed to write {BOOTSTRAP_NAME}: {e}"))?;
    installed.push(BOOTSTRAP_NAME.to_string());

    // Delete compiled cache so Ren'Py picks up the new script
    let rpyc = game_dir.join(format!("{BOOTSTRAP_NAME}c"));
    let _ = files.remove_file(&rpyc);

    // Write manifest for disable_fonts
    let manifest = FontManifest { files: installed };
    let manifest_path = game_dir.join(MANIFEST_NAME);
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    files.write(&manifest_path, json.as_bytes()).map_err(|e| format!("Failed to write manifest: {e}"))?;

    Ok(())
}

/// Apply OpenDyslexic using Ren'Py's native accessibility font assets and transform.
pub fn apply_dyslexic(game_path: &Path) -> Result<(), String> {
    let files = GameFiles::title(game_path);
    let project_root = super::project::find_project_root(game_path)?;
    let game_dir = project_root.join("game");
    if !files.is_dir(&game_dir) {
        return Err(format!(
            "game/ directory not found under {}",
            project_root.display()
        ));
    }

    let bootstrap = r#"# VNCove — OpenDyslexic accessibility font injection (auto-generated, safe to delete)
init -1 python:
    try:
        _preferences.font_transform = "opendyslexic"
    except Exception:
        pass
    try:
        gui.text_font = "_OpenDyslexic3-Regular.ttf"
        gui.name_font = "_OpenDyslexic3-Regular.ttf"
        gui.interface_font = "_OpenDyslexic3-Regular.ttf"
    except Exception:
        pass
"#;
    let rpy_path = game_dir.join(BOOTSTRAP_NAME);
    files
        .write(&rpy_path, bootstrap.as_bytes())
        .map_err(|e| format!("Failed to write {BOOTSTRAP_NAME}: {e}"))?;

    let rpyc = game_dir.join(format!("{BOOTSTRAP_NAME}c"));
    let _ = files.remove_file(&rpyc);

    let manifest = FontManifest {
        files: vec![BOOTSTRAP_NAME.to_string()],
    };
    let manifest_path = game_dir.join(MANIFEST_NAME);
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    files.write(&manifest_path, json.as_bytes()).map_err(|e| format!("Failed to write manifest: {e}"))?;

    Ok(())
}

/// Remove previously injected font files and bootstrap script.
pub fn disable(ctx: &FontCtx<'_>) -> Result<(), String> {
    let files = GameFiles::title(ctx.game_path);
    let game_dir = ctx.project_root.join("game");
    let manifest_path = game_dir.join(MANIFEST_NAME);

    if !files.exists(&manifest_path) {
        // No manifest → try removing bootstrap only
        return files.remove_file(&game_dir.join(BOOTSTRAP_NAME)).map_err(|e| e.to_string());
    }

    let raw = files.read_to_string(&manifest_path).map_err(|e| e.to_string())?;
    let manifest: FontManifest = serde_json::from_str(&raw).map_err(|e| e.to_string())?;

    // The list lies in the game's folder, so the game could have written it.
    for name in manifest.files.iter().filter(|name| *name == BOOTSTRAP_NAME || is_font_name(name)) {
        let _ = files.remove_file(&game_dir.join(name));
        // Also remove compiled .rpyc if it's a .rpy
        if name.ends_with(".rpy") {
            let rpyc = game_dir.join(format!("{name}c"));
            let _ = files.remove_file(&rpyc);
        }
    }

    // Remove the manifest itself
    let _ = files.remove_file(&manifest_path);

    Ok(())
}

/// Check whether fonts are currently injected.
pub fn is_active(game_path: &Path) -> bool {
    super::project::find_project_root(game_path)
        .is_ok_and(|root| GameFiles::title(game_path).exists(&root.join("game").join(BOOTSTRAP_NAME)))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    struct Lab {
        dir: tempfile::TempDir,
        game: PathBuf,
        private: PathBuf,
    }

    fn lab() -> Lab {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("Title/game");
        fs::create_dir_all(&game).unwrap();
        let private = dir.path().join("diary.txt");
        fs::write(&private, "mine").unwrap();
        Lab { game, private, dir }
    }

    fn turn_off(lab: &Lab) {
        let root = lab.game.parent().unwrap();
        disable(&FontCtx { game_path: root, project_root: root, font_paths: &[], app_data: lab.dir.path() }).unwrap();
    }

    #[test]
    fn a_font_list_from_the_game_cannot_delete_other_files() {
        let lab = lab();
        fs::write(lab.game.join("script.rpyc"), "story").unwrap();
        let named = ["../../diary.txt", lab.private.to_str().unwrap(), "script.rpyc"];
        fs::write(lab.game.join(MANIFEST_NAME), serde_json::json!({ "files": named }).to_string()).unwrap();
        turn_off(&lab);
        assert!(lab.private.exists());
        assert!(lab.game.join("script.rpyc").exists());
    }

    #[test]
    fn fonts_can_be_added_and_removed() {
        let lab = lab();
        let font = lab.dir.path().join("Nice.TTF");
        fs::write(&font, "font").unwrap();
        let root = lab.game.parent().unwrap();
        let ctx = FontCtx { game_path: root, project_root: root, font_paths: &[font], app_data: lab.dir.path() };
        apply(&ctx).unwrap();
        assert!(lab.game.join("Nice.TTF").exists() && lab.game.join(BOOTSTRAP_NAME).exists());
        turn_off(&lab);
        assert_eq!(fs::read_dir(&lab.game).unwrap().count(), 0);
    }

    #[test]
    #[cfg(unix)]
    fn adding_fonts_does_not_write_through_links() {
        let lab = lab();
        for name in [BOOTSTRAP_NAME, MANIFEST_NAME, "Nice.ttf"] {
            std::os::unix::fs::symlink(&lab.private, lab.game.join(name)).unwrap();
        }
        let font = lab.dir.path().join("Nice.ttf");
        fs::write(&font, "font").unwrap();
        let root = lab.game.parent().unwrap();
        apply(&FontCtx { game_path: root, project_root: root, font_paths: &[font], app_data: lab.dir.path() }).unwrap();
        apply_dyslexic(root).unwrap();
        assert_eq!(fs::read_to_string(&lab.private).unwrap(), "mine");
    }
}
