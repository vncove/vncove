//! Ren'Py engine core.

mod appearance;
mod image_defs;
mod saved_scene;
mod art;
pub mod characters;
mod detect;
pub mod fonts;
pub mod launch;
pub mod length;
mod music;
mod progress;
mod project;
pub mod compiled;
pub mod pickle;
pub mod routes;
mod runtime;
pub(crate) mod script_folders;
pub(crate) use runtime::{discover_sdk_version, sdk_version, without_build};
pub(crate) mod saves;
pub(crate) mod title;
mod tokens;
pub mod translate;
pub mod tweaks;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{
    ArtCtx, CoreCapabilities, EngineCore, FeatureOpts, FontCtx, GalleryImage, LaunchCtx,
    MusicCtx, RuntimeInfo, SaveCtx, TextUnit, TrackItem, TranslateCtx, TranslateSnapshot,
    TranslationLayerStatus,
};
use crate::cores::host;
use crate::engine::Engine;
use crate::saves::SaveSlot;

pub use detect::score_zip_entry;
pub(crate) use saves::discover_save_directory;
pub use length::ScriptLengthEstimate;

/// Whether something in `game/` can be what VNCove puts there: its scripts for fonts, translations
/// and tweaks, the fonts themselves, translation packs and its own notes. No game is only that.
pub fn is_added_by_vncove(name: &str) -> bool {
    name.starts_with('.')
        || name.starts_with("00shelf_")
        || name.starts_with("00_shelf_")
        || name.eq_ignore_ascii_case("tl")
        || fonts::is_font_name(name)
}

pub struct RenPyCore;

impl EngineCore for RenPyCore {
    fn id(&self) -> Engine {
        Engine::RenPy
    }

    fn label(&self) -> &'static str {
        "Ren'Py"
    }

    fn capabilities(&self) -> CoreCapabilities {
        CoreCapabilities::renpy()
    }

    fn detect_score(&self, path: &Path) -> i32 {
        detect::score(path)
    }

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<host::SpawnedProcess, String> {
        launch::launch_or_wine(ctx)
    }

    fn launch_env_extras(&self, opts: &FeatureOpts) -> HashMap<String, String> {
        let mut m = HashMap::new();
        if opts.a11y_tts {
            m.insert("RENPY_SELF_VOICING".into(), "1".into());
        }
        // Not `override_annoyances`: the tweaks replaced it, and starting VNCove turned it into them.
        if let Some(ref tweaks_json) = opts.tweaks {
            if let Ok(tw) = serde_json::from_str::<tweaks::RenpyTweaks>(tweaks_json) {
                for (k, v) in tweaks::build_env_vars(&tw) {
                    m.insert(k, v);
                }
            }
        }
        if let Some(ref slot) = opts.load_slot {
            if !slot.is_empty() {
                m.insert("RENPY_AUTO_LOAD".into(), slot.clone());
            }
        }
        m
    }

    fn prepare_sandbox(&self, sandbox_root: &Path) -> Result<(), String> {
        let renpy = saves::sandbox_renpy_saves_root(saves::HOST_RENPY_OS, sandbox_root);
        let files = crate::game_files::GameFiles::title(sandbox_root);
        files.create_dir_all(&renpy).map_err(|e| e.to_string())?;
        // Without this, Ren'Py asks about each save from outside the sandbox.
        let _ = tokens::trust_own_saves(&files, &renpy, saves::host_renpy_saves_root().as_deref());
        Ok(())
    }

    fn asks_before_loading(&self, ctx: &SaveCtx<'_>, slot_id: &str) -> bool {
        let Some(save_dir) = saves::candidate_dirs(ctx).into_iter().next() else { return false };
        saves::file_to_load(ctx, slot_id)
            .is_some_and(|(files, save)| tokens::asks_before_loading(&files, &save, &save_dir))
    }

    /// Ren'Py also keeps a copy of its saves in `game/saves`. It copes with the rest of the
    /// folder being read-only.
    fn writable_dirs(&self, game_path: &Path) -> Vec<PathBuf> {
        let root = project::find_project_root(game_path).unwrap_or_else(|_| game_path.to_path_buf());
        vec![root.join("game").join("saves")]
    }

    /// Ren'Py writes its logs beside `game` on every start, when it may.
    fn changes_while_playing(&self, name: &str) -> bool {
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", name));
        matches!(file, "log.txt" | "traceback.txt" | "errors.txt")
            && ((!folder.contains('/') && folder != "game")
                || ["", "/autorun"].iter().any(|inner| {
                    let app = format!("Contents/Resources{inner}");
                    folder == app || folder.ends_with(&format!(".app/{app}"))
                }))
    }

    fn script_folders(&self, title: &Path) -> Vec<PathBuf> {
        script_folders::script_folders(title).folders.iter().cloned().collect()
    }

    /// Some games keep a file for each character in a `characters` folder beside `game`, and
    /// change it as part of the story. Ren'Py itself has no such folder.
    fn needs_own_copy(&self, game_path: &Path, has_one: bool) -> bool {
        // Without its sandbox, the story may have deleted the last of these from the installed game.
        if has_one {
            return true;
        }
        let Ok(root) = project::find_project_root(game_path) else { return false };
        let files = crate::game_files::GameFiles::title(game_path);
        files.items(&root.join("characters")).iter().any(|item| item.name().to_ascii_lowercase().ends_with(".chr"))
    }

    /// Notes, pictures, sounds and markers without an ending. Ren'Py runs `environment.txt` as
    /// Python, and anything in the folders left out here could belong to a program.
    fn is_story_file(&self, name: &str) -> bool {
        const DATA: &[&str] = &[
            "bmp", "chr", "csv", "dat", "gif", "jpeg", "jpg", "json", "log", "mp3", "ogg", "opus", "png", "sav", "save",
            "txt", "wav", "webp",
        ];
        const RUNS: &[&str] = &["lib", "renpy", "update", "game/cache", "game/saves"];
        let name = name.to_ascii_lowercase();
        let (folder, file) = name.rsplit_once('/').unwrap_or(("", &name));
        let runs = RUNS.iter().any(|dir| folder.strip_prefix(dir).is_some_and(|rest| rest.is_empty() || rest.starts_with('/')));
        // In whatever folder the scripts are.
        !runs
            && !folder.split('/').any(|step| step == "python-packages")
            && !folder.contains('.')
            && file != "environment.txt"
            && file.rsplit_once('.').is_none_or(|(stem, kind)| !stem.is_empty() && DATA.contains(&kind))
    }

    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        saves::candidate_dirs(ctx)
    }

    /// Compiled scripts that still have their source, and what Ren'Py caches.
    fn makes_file_again(&self, name: &str, is_there: &dyn Fn(&str) -> bool) -> bool {
        let lower = name.to_ascii_lowercase();
        let (folder, file) = lower.rsplit_once('/').unwrap_or(("", &lower));
        let is_cache = file.strip_suffix(".rpyb").is_some_and(|stem| ["bytecode", "py", "screens", "styles"].iter().any(|made| stem.starts_with(made)))
            || matches!(file, "build_info.json" | "shaders.txt");
        // `__pycache__/x.cpython-39.pyc` is made from `x.py`.
        let from_python = name.rsplit_once("__pycache__/").is_some_and(|(above, file)| {
            lower.ends_with(".pyc") && is_there(&format!("{above}{}.py", file.split('.').next().unwrap_or_default()))
        });
        is_cache && (folder == "game/cache" || folder.ends_with("/game/cache"))
            || from_python
            || (lower.ends_with(".rpyc") || lower.ends_with(".rpymc")) && is_there(&name[..name.len() - 1])
    }

    /// The rest in its folders is made for one computer, or can be made again.
    fn holds_progress(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        (name.ends_with(".save") && !name.starts_with("_tracesave-")) || name == "persistent" || name.starts_with("persistent.")
    }

    fn mirrors_saves(&self) -> bool {
        true
    }

    fn is_slot_file(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        lower.ends_with(".save") && !lower.starts_with("_tracesave-")
    }

    fn backup_slot_id(&self, name: &str) -> Option<String> {
        let (_, original) = name.split_once('_')?;
        self.is_slot_file(original).then(|| saves::slot_id_from_filename(original))
    }

    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        saves::list_slots(ctx)
    }

    fn slot_launch_env(&self, slot_id: &str) -> HashMap<String, String> {
        let mut m = HashMap::new();
        m.insert("RENPY_AUTO_LOAD".into(), slot_id.to_string());
        m
    }

    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)> {
        title::discover_titles(path)
    }

    fn discover_version(&self, path: &Path) -> Option<String> {
        title::discover_version(path)
    }

    fn has_protected_archives(&self, path: &Path) -> bool {
        compiled::has_protected_archives(path)
    }

    // -- Phase B1: project root --

    fn project_root(&self, install_path: &Path) -> Result<PathBuf, String> {
        project::find_project_root(install_path)
    }

    // -- Phase B2: host runtime match --

    fn match_host_runtime(
        &self,
        detected_version: Option<&str>,
        last_played_on: Option<&str>,
        registered: &[RuntimeInfo],
    ) -> Option<PathBuf> {
        runtime::match_runtime(detected_version, last_played_on, registered)
    }

    // -- Phase C: translate --

    fn extract_text_units(&self, ctx: &TranslateCtx<'_>) -> Result<Vec<TextUnit>, String> {
        translate::extract_text_units(ctx)
    }

    fn apply_translation(&self, ctx: &TranslateCtx<'_>) -> Result<TranslateSnapshot, String> {
        translate::apply_translation(ctx)
    }

    fn disable_translation(&self, ctx: &TranslateCtx<'_>) -> Result<(), String> {
        translate::disable_translation(ctx)
    }

    fn re_enable_translation(
        &self,
        game_path: &Path,
        lang: Option<&str>,
    ) -> Result<TranslateSnapshot, String> {
        translate::re_enable_translation(game_path, lang)
    }

    fn translation_layer_status(&self, game_path: &Path) -> TranslationLayerStatus {
        translate::layer_status(game_path)
    }

    // -- Phase F: fonts --

    fn apply_fonts(&self, ctx: &FontCtx<'_>) -> Result<(), String> {
        fonts::apply(ctx)
    }

    fn disable_fonts(&self, ctx: &FontCtx<'_>) -> Result<(), String> {
        fonts::disable(ctx)
    }

    fn fonts_layer_active(&self, game_path: &Path) -> bool {
        fonts::is_active(game_path)
    }

    // -- Phase D: art gallery --

    fn extract_art(&self, ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String> {
        art::extract(ctx)
    }

    fn list_art(&self, ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String> {
        art::list(ctx)
    }

    // -- Music shelf --

    fn extract_music(&self, ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
        music::extract(ctx)
    }

    fn list_music(&self, ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
        music::list(ctx)
    }

    fn former_speaker_target<'a>(&self, old: &'a crate::db::GameCharacter) -> Option<&'a str> {
        let var = old.notes.as_deref()?.split('|')
            .find_map(|field| field.trim().strip_prefix("Ren'Py var: "))?;
        characters::chat_base(&old.name, var, !old.notes.as_deref()?.contains("Lines:"))
    }

    fn extract_characters(
        &self,
        ctx: &SaveCtx<'_>,
        extra_image_roots: &[PathBuf],
        portrait_cache: Option<&Path>,
    ) -> Result<Vec<crate::db::GameCharacter>, String> {
        Ok(characters::extract_characters_with(ctx, extra_image_roots, portrait_cache))
    }

    fn character_save_files(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        let (files, dirs) = saves::own_save_dirs(ctx);
        let mut found = characters::recent_save_files(&files, &dirs);
        found.extend(dirs.iter().map(|dir| dir.join("persistent")).filter(|path| files.is_file(path)));
        found.sort();
        found
    }

    fn extract_characters_with_progress(
        &self,
        ctx: &SaveCtx<'_>,
        extra_image_roots: &[PathBuf],
        portrait_cache: Option<&Path>,
        report: &dyn Fn(&str, usize, usize),
    ) -> Result<super::CharacterScan, String> {
        Ok(characters::extract_with_progress(ctx, extra_image_roots, portrait_cache, report, true))
    }

    fn estimate_script_length(&self, game_path: &Path) -> Result<Option<ScriptLengthEstimate>, String> {
        Ok(length::estimate_script_length(game_path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The title's page shows a tick for each tweak, and nothing else may come with it.
    #[test]
    fn a_launch_sets_only_the_tweaks_that_are_ticked() {
        let env = |tweaks: &str| {
            let opts = FeatureOpts { override_annoyances: true, tweaks: Some(tweaks.into()), ..Default::default() };
            let mut names: Vec<_> = RenPyCore.launch_env_extras(&opts).into_keys().collect();
            names.sort();
            names
        };
        assert!(env("{}").is_empty());
        assert!(env(r#"{"skip_unseen":true}"#).is_empty());
        assert_eq!(env(r#"{"skip_splashscreen":true}"#), ["RENPY_SKIP_SPLASHSCREEN"]);
        assert_eq!(env(r#"{"force_windowed":true}"#), ["RENPY_DISABLE_FULLSCREEN"]);
    }
}
