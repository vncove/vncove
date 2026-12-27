//! Unity engine core implementation.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{CoreCapabilities, EngineCore, FeatureOpts, LaunchCtx, SaveCtx};
use crate::cores::host;
use crate::engine::Engine;
use crate::game_files::GameFiles;
use crate::sandbox;
use crate::saves::SaveSlot;

pub struct UnityCore;

impl EngineCore for UnityCore {
    fn id(&self) -> Engine {
        Engine::Unity
    }

    fn label(&self) -> &'static str {
        "Unity"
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
        if ["UnityPlayer.dll", "UnityPlayer.so", "UnityPlayer.dylib"].iter().any(|name| files.exists(&path.join(name))) {
            return 120;
        }

        // Check for Data directories
        for item in files.items(path).iter().filter(|item| item.is_dir()) {
            let (p, name) = (item.path(), item.name());
            if (name.ends_with("_Data") || name == "Data")
                && ["resources.assets", "level0", "app.info"].iter().any(|name| files.exists(&p.join(name)))
            {
                return 120;
            }
        }

        // Check inside macOS .app bundles
        #[cfg(target_os = "macos")]
        {
            for app in host::find_app_bundles(path) {
                if files.exists(&app.join("Contents").join("Frameworks").join("UnityPlayer.dylib")) {
                    return 120;
                }
                let data = app.join("Contents").join("Resources").join("Data");
                if files.exists(&data.join("resources.assets")) || files.exists(&data.join("app.info")) {
                    return 120;
                }
            }
        }

        0
    }

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<host::SpawnedProcess, String> {
        let args: &[&str] = if ctx.opts.override_annoyances {
            &["-screen-fullscreen", "0"]
        } else {
            &[]
        };
        host::launch_generic(ctx, args, "Unity title")
    }

    fn launch_env_extras(&self, _opts: &FeatureOpts) -> HashMap<String, String> {
        HashMap::new()
    }

    fn prepare_sandbox(&self, _sandbox_root: &Path) -> Result<(), String> {
        Ok(())
    }

    /// Unity saves in the reader's home, which the sandbox replaces.
    fn writable_dirs(&self, _game_path: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    fn makes_folder_again(&self, name: &str) -> bool {
        ["Unity", "com.unity.addressables"].contains(&name)
    }

    /// Its log, which older versions keep beside the game's data.
    fn makes_file_again(&self, name: &str, _is_there: &dyn Fn(&str) -> bool) -> bool {
        name.split_once('/').is_some_and(|(folder, file)| folder.ends_with("_Data") && file == "output_log.txt")
    }

    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let (mut company, mut product) = self.extract_company_and_product(ctx.game_path);
        // The game chooses both names.
        for name in [&mut company, &mut product] {
            if !sandbox::is_plain_name(name) {
                *name = "UnityGame".into();
            }
        }

        // 1. Sandboxed directories
        if ctx.sandboxed {
            if let Some(ad) = ctx.app_data {
                let sb_root = sandbox::sandbox_root(ad, ctx.game_id);
                let home = sandbox::sandbox_home(&sb_root);
                #[cfg(target_os = "macos")]
                {
                    dirs.push(home.join("Library").join("Application Support").join(&company).join(&product));
                }
                #[cfg(target_os = "windows")]
                {
                    dirs.push(home.join("AppData").join("LocalLow").join(&company).join(&product));
                    dirs.push(sb_root.join("xdg-data").join(&company).join(&product));
                }
                #[cfg(not(any(target_os = "macos", target_os = "windows")))]
                {
                    dirs.push(sb_root.join("xdg-config").join("unity3d").join(&company).join(&product));
                    dirs.push(home.join(".config").join("unity3d").join(&company).join(&product));
                }
            }
        }

        // 2. Host standard directories. A sandboxed title can't save there, and the game names the
        // folder, so for one VNCove leaves them alone.
        if !ctx.sandboxed {
            #[cfg(target_os = "macos")]
            {
                if let Some(home) = crate::sandbox::reader_folder("HOME") {
                    dirs.push(home.join("Library").join("Application Support").join(&company).join(&product));
                }
            }
            #[cfg(target_os = "windows")]
            {
                if let Some(userprofile) = crate::sandbox::reader_folder("USERPROFILE") {
                    dirs.push(userprofile.join("AppData").join("LocalLow").join(&company).join(&product));
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                if let Some(home) = crate::sandbox::reader_folder("HOME") {
                    dirs.push(home.join(".config").join("unity3d").join(&company).join(&product));
                }
            }
        }

        // 3. In-tree fallbacks
        dirs.push(ctx.game_path.join("SaveData"));
        dirs.push(ctx.game_path.join("saves"));

        dirs
    }

    fn is_slot_file(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        lower.ends_with(".save")
            || lower.ends_with(".sav")
            || lower.ends_with(".dat")
            || lower.ends_with(".json")
            || lower.ends_with(".bin")
            || lower.ends_with(".es3")
            || lower.starts_with("save")
    }

    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        crate::saves::list_plain_slots(super::get(self.id()), ctx, "unity_save")
    }

    fn slot_launch_env(&self, _slot_id: &str) -> HashMap<String, String> {
        HashMap::new()
    }

    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)> {
        // Never the folder's name: a title found here is sent to VNDB without a check.
        self.app_info(path).filter(|(_, product)| product != "UnityGame").map(|(_, product)| (100, product)).into_iter().collect()
    }

    fn discover_version(&self, _path: &Path) -> Option<String> {
        None
    }
}

impl UnityCore {
    /// The company and product the game's `app.info` names.
    fn app_info(&self, path: &Path) -> Option<(String, String)> {
        // Look for app.info in *_Data or Data/
        let files = GameFiles::title(path);
        let names = |app_info: &Path| {
            let content = files.read_to_string(app_info).ok()?;
            let mut lines = content.lines().map(|line| line.trim().to_string());
            let (company, product) = (lines.next()?, lines.next()?);
            (!company.is_empty() && !product.is_empty()).then_some((company, product))
        };
        let own = files.items(path).iter().find_map(|item| names(&item.path().join("app.info")));
        #[cfg(target_os = "macos")]
        let own = own.or_else(|| names(&host::find_app_bundles(path).first()?.join("Contents/Resources/Data/app.info")));
        own
    }

    /// Company and product as in the path of the save folder, or a guess from the names of the app and
    /// the folder.
    fn extract_company_and_product(&self, path: &Path) -> (String, String) {
        if let Some(own) = self.app_info(path) {
            return own;
        }
        #[cfg(target_os = "macos")]
        if let Some(stem) = host::find_app_bundles(path).first().and_then(|app| app.file_stem()) {
            return ("DefaultCompany".into(), stem.to_string_lossy().into_owned());
        }

        let fallback_prod = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| "UnityGame".into());
        ("DefaultCompany".into(), fallback_prod)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    fn detects_unity_player() {
        let core = UnityCore;
        let temp = tempfile::tempdir().unwrap();
        let player = temp.path().join("UnityPlayer.dll");
        fs::write(&player, b"MZ").unwrap();

        assert_eq!(core.detect_score(temp.path()), 120);
    }

    #[test]
    fn parses_app_info() {
        let core = UnityCore;
        let temp = tempfile::tempdir().unwrap();
        let data_dir = temp.path().join("Game_Data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("app.info"), "MyStudio\nEpicVisualNovel\n").unwrap();

        let (company, product) = core.extract_company_and_product(temp.path());
        assert_eq!(company, "MyStudio");
        assert_eq!(product, "EpicVisualNovel");
    }

    #[test]
    fn test_unity_sandboxed_saves() {
        let core = UnityCore;
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_dir = temp.path().join("MyUnityGame");
        let data_dir = game_dir.join("Game_Data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("app.info"), "MyStudio\nEpicVisualNovel\n").unwrap();

        let game_id = "unity_sb_test";
        let root = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();

        let ctx = SaveCtx {
            game_id,
            game_path: &game_dir,
            sandboxed: true,
            app_data: Some(&app_data),
        };

        let dirs = core.save_dirs(&ctx);
        assert!(!dirs.is_empty());
        // Verify sandboxed directory resides under the sandbox root
        assert!(dirs[0].starts_with(&root));

        // Create a fake save in the sandboxed dir
        fs::create_dir_all(&dirs[0]).unwrap();
        let save_file = dirs[0].join("save01.dat");
        fs::write(&save_file, b"unity_save_data").unwrap();

        let slots = core.list_slots(&ctx);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].slot_name, "save01.dat");
    }

    #[test]
    fn studio_and_product_names_never_lead_out_of_the_save_folder() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_path = temp.path().join("Game");
        fs::create_dir_all(game_path.join("Game_Data")).unwrap();
        let ctx = SaveCtx { game_id: "g", game_path: &game_path, sandboxed: true, app_data: Some(&app_data) };
        let own = |company: &str, product: &str| {
            fs::write(game_path.join("Game_Data/app.info"), format!("{company}\n{product}\n")).unwrap();
            UnityCore.save_dirs(&ctx).remove(0)
        };
        let honest = own("Studio", "Novel");
        let base = honest.ancestors().nth(2).unwrap();
        let private = temp.path().join("private").to_string_lossy().into_owned();
        for (company, product) in [("..", ".."), (private.as_str(), "x"), ("x", private.as_str()), ("../..", "x")] {
            let dir = own(company, product);
            assert_eq!(dir.ancestors().nth(2).unwrap(), base, "{company}, {product}");
            assert!(!dir.components().any(|c| c.as_os_str() == ".."), "{}", dir.display());
        }
    }
}
