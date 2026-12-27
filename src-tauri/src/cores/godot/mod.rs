//! Godot engine core implementation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{CoreCapabilities, EngineCore, FeatureOpts, LaunchCtx, SaveCtx};
use crate::cores::host;
use crate::engine::Engine;
use crate::game_files::GameFiles;
use crate::sandbox;
use crate::saves::SaveSlot;

pub struct GodotCore;

impl EngineCore for GodotCore {
    fn id(&self) -> Engine {
        Engine::Godot
    }

    fn label(&self) -> &'static str {
        "Godot"
    }

    fn capabilities(&self) -> CoreCapabilities {
        CoreCapabilities {
            saves_supported: true,
            continue_supported: false,
            load_slot_supported: false,
            runtime_pin: false,
            a11y_tts: false,
            override_annoyances: true,
            progress_dialogue: false,
            progress_manual: true,
            host_runtime_match: false,
            translate_batch: false,
            fonts_layer: false,
            art_gallery: false,
            music_extractor: false,
            character_scan: false,
        }
    }

    fn detect_score(&self, path: &Path) -> i32 {
        let files = GameFiles::title(path);
        if files.exists(&path.join("project.godot")) || files.exists(&path.join("project.binary")) {
            return 120;
        }

        // Check for .pck files in root
        let has_pack = |dir: &Path| {
            files.items(dir).iter().any(|e| e.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pck")))
        };
        if has_pack(path) {
            return 115;
        }

        // Check inside macOS .app bundles
        #[cfg(target_os = "macos")]
        {
            for app in host::find_app_bundles(path) {
                if has_pack(&app.join("Contents").join("Resources")) {
                    return 115;
                }
            }
        }

        0
    }

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<host::SpawnedProcess, String> {
        host::launch_generic(ctx, &[], "Godot title")
    }

    fn launch_env_extras(&self, _opts: &FeatureOpts) -> HashMap<String, String> {
        HashMap::new()
    }

    fn prepare_sandbox(&self, _sandbox_root: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Godot saves in the reader's home, which the sandbox replaces.
    fn writable_dirs(&self, _game_path: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    fn makes_folder_again(&self, name: &str) -> bool {
        ["logs", "shader_cache", "vulkan"].contains(&name)
    }

    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        // The game chooses its name. Godot swaps what a folder name can't hold for dashes.
        let project_name = self.extract_project_name(ctx.game_path)
            .map(|name| name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-"))
            .filter(|name| sandbox::is_plain_name(name))
            .unwrap_or_else(|| {
                ctx.game_path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "GodotGame".into())
            });

        // 1. Sandboxed directories
        if ctx.sandboxed {
            if let Some(ad) = ctx.app_data {
                let sb_root = sandbox::sandbox_root(ad, ctx.game_id);
                let home = sandbox::sandbox_home(&sb_root);
                #[cfg(target_os = "macos")]
                {
                    dirs.push(home.join("Library").join("Application Support").join("Godot").join("app_userdata").join(&project_name));
                }
                #[cfg(target_os = "windows")]
                {
                    // Godot goes by `APPDATA`, which the sandbox sets to this.
                    dirs.push(sb_root.join("xdg-config").join("Godot").join("app_userdata").join(&project_name));
                    dirs.push(home.join("AppData").join("Roaming").join("Godot").join("app_userdata").join(&project_name));
                }
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                {
                    dirs.push(sb_root.join("xdg-data").join("godot").join("app_userdata").join(&project_name));
                    dirs.push(home.join(".local").join("share").join("godot").join("app_userdata").join(&project_name));
                }
            }
        }

        // 2. Host standard directories. A sandboxed title can't save there, and the game names the
        // folder, so for one VNCove leaves them alone.
        if !ctx.sandboxed {
            #[cfg(target_os = "macos")]
            {
                if let Some(home) = crate::sandbox::reader_folder("HOME") {
                    dirs.push(home.join("Library").join("Application Support").join("Godot").join("app_userdata").join(&project_name));
                }
            }
            #[cfg(target_os = "windows")]
            {
                if let Some(appdata) = crate::sandbox::reader_folder("APPDATA") {
                    dirs.push(appdata.join("Godot").join("app_userdata").join(&project_name));
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                if let Some(home) = crate::sandbox::reader_folder("HOME") {
                    dirs.push(home.join(".local").join("share").join("godot").join("app_userdata").join(&project_name));
                }
            }
        }

        // 3. In-tree fallbacks
        dirs.push(ctx.game_path.join("user"));
        dirs.push(ctx.game_path.join("saves"));

        dirs
    }

    fn is_slot_file(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        lower.ends_with(".save")
            || lower.ends_with(".dat")
            || lower.ends_with(".json")
            || lower.ends_with(".cfg")
            || lower.ends_with(".bin")
            || lower.ends_with(".sav")
            || lower.starts_with("save")
    }

    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        crate::saves::list_plain_slots(super::get(self.id()), ctx, "godot_save")
    }

    fn slot_launch_env(&self, _slot_id: &str) -> HashMap<String, String> {
        HashMap::new()
    }

    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)> {
        let mut titles = Vec::new();
        if let Some(name) = self.extract_project_name(path) {
            titles.push((100, name));
        }
        titles
    }

    fn discover_version(&self, path: &Path) -> Option<String> {
        let files = GameFiles::title(path);
        let proj = path.join("project.godot");
        if let Ok(content) = files.read_to_string(&proj) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("config/version=") {
                    let ver = trimmed.trim_start_matches("config/version=").trim_matches('"');
                    if !ver.is_empty() {
                        return Some(ver.to_string());
                    }
                }
            }
        }
        None
    }
}

impl GodotCore {
    fn extract_project_name(&self, path: &Path) -> Option<String> {
        let files = GameFiles::title(path);
        let proj = path.join("project.godot");
        if let Ok(content) = files.read_to_string(&proj) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with("config/name=") {
                    let name = trimmed.trim_start_matches("config/name=").trim_matches('"');
                    if !name.is_empty() {
                        return Some(name.to_string());
                    }
                }
            }
        }
        // Fallback: check .pck stem
        for p in files.items(path).iter().map(|item| item.path()) {
            if p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pck")) {
                if let Some(stem) = p.file_stem() {
                    let s = stem.to_string_lossy().into_owned();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    fn detects_project_godot() {
        let core = GodotCore;
        let temp = tempfile::tempdir().unwrap();
        let proj_file = temp.path().join("project.godot");
        fs::write(&proj_file, "config/name=\"Test Godot VN\"\nconfig/version=\"1.2.3\"\n").unwrap();

        assert_eq!(core.detect_score(temp.path()), 120);
        let titles = core.discover_titles(temp.path());
        assert_eq!(titles.first().map(|t| t.1.as_str()), Some("Test Godot VN"));
        assert_eq!(core.discover_version(temp.path()), Some("1.2.3".into()));
    }

    /// Godot finds its folder by one of the variables that the sandbox sets. Saves that move into
    /// the sandbox have to go there.
    #[test]
    fn the_first_save_folder_is_the_one_godot_uses_in_the_sandbox() {
        let temp = tempfile::tempdir().unwrap();
        let ctx = SaveCtx { game_id: "g", game_path: &temp.path().join("Title"), sandboxed: true, app_data: Some(temp.path()) };
        let env: HashMap<_, _> = sandbox::launch_env(&sandbox::sandbox_root(temp.path(), "g")).into_iter().collect();
        let base = if cfg!(target_os = "macos") {
            Path::new(&env["HOME"]).join("Library/Application Support/Godot")
        } else if cfg!(windows) {
            Path::new(&env["APPDATA"]).join("Godot")
        } else {
            Path::new(&env["XDG_DATA_HOME"]).join("godot")
        };
        assert_eq!(GodotCore.save_dirs(&ctx)[0], base.join("app_userdata/Title"));
    }

    #[test]
    fn test_godot_sandboxed_saves() {
        let core = GodotCore;
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_dir = temp.path().join("MyGodotGame");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(game_dir.join("project.godot"), "config/name=\"MyGodotGame\"\n").unwrap();

        let game_id = "godot_sb_test";
        let root = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();

        let ctx = SaveCtx {
            game_id,
            game_path: &game_dir,
            sandboxed: true,
            app_data: Some(&app_data),
        };

        let dirs = core.save_dirs(&ctx);
        assert!(!dirs.is_empty());
        // Verify candidate directory resides under the sandbox root
        assert!(dirs[0].starts_with(&root));

        // Create a fake save in the sandboxed dir
        fs::create_dir_all(&dirs[0]).unwrap();
        let save_file = dirs[0].join("save01.save");
        fs::write(&save_file, b"godot_save_data").unwrap();

        let slots = core.list_slots(&ctx);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].slot_name, "save01.save");
    }

    #[test]
    fn a_project_name_never_leads_out_of_the_save_folder() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_path = temp.path().join("Game");
        fs::create_dir_all(&game_path).unwrap();
        let ctx = SaveCtx { game_id: "g", game_path: &game_path, sandboxed: true, app_data: Some(&app_data) };
        let private = temp.path().join("private").to_string_lossy().into_owned();
        for name in ["../../../../../../private", private.as_str(), "..", ".", r"C:\Users", r"..\..\private"] {
            fs::write(game_path.join("project.godot"), format!("config/name=\"{name}\"\n")).unwrap();
            let dir = GodotCore.save_dirs(&ctx).remove(0);
            let parent = dir.parent().unwrap();
            assert!(parent.ends_with("app_userdata") && dir.starts_with(&app_data), "{name}: {}", dir.display());
        }
        // Godot itself turns what a folder can't hold into dashes.
        fs::write(game_path.join("project.godot"), "config/name=\"Echo: Part 1/2\"\n").unwrap();
        assert!(GodotCore.save_dirs(&ctx)[0].ends_with("app_userdata/Echo- Part 1-2"));
    }
}
