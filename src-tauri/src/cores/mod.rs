//! Pluggable engine cores: detect, launch, saves, title, capabilities.
//!
//! Adding an engine = new module under `cores/` + register in `registry`.

pub mod godot;
pub mod host;
pub mod placeholder;
pub mod registry;
pub mod renpy;
pub mod unity;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use crate::art::GalleryImage;
pub use crate::music::TrackItem;

use crate::containment::Containment;
use crate::engine::{Engine, LaunchOptions};
use crate::game_files::GameFiles;
use crate::saves::SaveSlot;
use host::SpawnedProcess;

pub use registry::{catalog, detect, detect_zip, get, get_by_str, CoreInfo};

/// Feature options that cores may honor at launch.
#[derive(Default, Clone, Debug)]
pub struct FeatureOpts {
    /// Pinned host runtime / SDK path (formerly Ren'Py-only `renpy_sdk`).
    pub pinned_runtime: Option<PathBuf>,
    pub a11y_tts: bool,
    pub a11y_fonts: bool,
    pub a11y_translate: bool,
    pub override_annoyances: bool,
    pub wine_prefix: Option<PathBuf>,
    /// Slot id for auto-load (e.g. Ren'Py `RENPY_AUTO_LOAD` / `1-1`).
    pub load_slot: Option<String>,
    /// Auto-matched host runtime path (Spark-style rehost, used before Wine).
    pub auto_matched_sdk: Option<PathBuf>,
    pub tweaks: Option<String>,
}

impl From<&LaunchOptions> for FeatureOpts {
    fn from(opts: &LaunchOptions) -> Self {
        Self {
            pinned_runtime: opts.pinned_runtime.clone(),
            a11y_tts: opts.a11y_tts,
            a11y_fonts: opts.a11y_fonts,
            a11y_translate: opts.a11y_translate,
            override_annoyances: opts.override_annoyances,
            wine_prefix: opts.wine_prefix.clone(),
            load_slot: opts.load_slot.clone(),
            auto_matched_sdk: opts.auto_matched_sdk.clone(),
            tweaks: opts.tweaks.clone(),
        }
    }
}

/// Context for launching a title.
pub struct LaunchCtx<'a> {
    pub game_path: &'a Path,
    pub env: Option<&'a HashMap<String, String>>,
    /// Whether the title is sandboxed, and what it may touch if so.
    pub containment: &'a Containment,
    pub opts: FeatureOpts,
}

/// Context for resolving and listing saves.
pub struct SaveCtx<'a> {
    pub game_id: &'a str,
    pub game_path: &'a Path,
    pub sandboxed: bool,
    pub app_data: Option<&'a Path>,
}

impl<'a> SaveCtx<'a> {
    pub fn of(game: &'a crate::db::Game, app_data: &'a Path) -> Self {
        Self {
            game_id: &game.id,
            game_path: Path::new(&game.path),
            sandboxed: game.sandboxed,
            app_data: Some(app_data),
        }
    }

    /// The title's own folders: its install folder, its sandbox and its private copy.
    pub fn own_files(&self) -> GameFiles {
        let files = GameFiles::title(self.game_path);
        match self.app_data {
            Some(app_data) => files
                .and_all(GameFiles::sandbox(app_data, self.game_id))
                .and_all(GameFiles::private_copy(app_data, self.game_id)),
            None => files,
        }
    }

    /// The title's own folders and, unless it is sandboxed, those among `dirs` where its engine
    /// saves elsewhere on this computer. A sandboxed title can't reach those, so VNCove must not
    /// on its behalf: the game picks the folder's name, and could name another title's.
    pub fn files_with(&self, dirs: &[PathBuf]) -> GameFiles {
        let own = self.own_files();
        if self.sandboxed {
            return own;
        }
        let elsewhere: Vec<_> = dirs.iter().filter(|dir| !own.holds(dir)).collect();
        elsewhere.into_iter().fold(own, |files, dir| files.and(dir))
    }
}

/// Capability flags for UI gating.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreCapabilities {
    pub saves_supported: bool,
    pub continue_supported: bool,
    pub load_slot_supported: bool,
    pub runtime_pin: bool,
    pub a11y_tts: bool,
    pub override_annoyances: bool,
    pub progress_dialogue: bool,
    pub progress_manual: bool,
    pub host_runtime_match: bool,
    pub translate_batch: bool,
    pub fonts_layer: bool,
    pub art_gallery: bool,
    pub music_extractor: bool,
    /// Can read the cast (names, portraits, met status) out of the game's own files.
    #[serde(default)]
    pub character_scan: bool,
}

impl CoreCapabilities {
    pub fn placeholder() -> Self {
        Self {
            saves_supported: false,
            continue_supported: false,
            load_slot_supported: false,
            runtime_pin: false,
            a11y_tts: false,
            override_annoyances: false,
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

    pub fn renpy() -> Self {
        Self {
            saves_supported: true,
            continue_supported: true,
            load_slot_supported: true,
            runtime_pin: true,
            a11y_tts: true,
            override_annoyances: true,
            progress_dialogue: false,
            progress_manual: true,
            host_runtime_match: true,
            translate_batch: cfg!(target_os = "macos"),
            fonts_layer: true,
            art_gallery: true,
            music_extractor: true,
            character_scan: true,
        }
    }
}

// ---------------------------------------------------------------------------
// Context structs for new trait methods
// ---------------------------------------------------------------------------

/// Context for translation operations.
pub struct TranslateCtx<'a> {
    pub game_path: &'a Path,
    pub project_root: &'a Path,
    pub target_lang: &'a str,
    pub app_data: &'a Path,
    /// Translated units for apply_translation: (source_text, translated_text).
    pub translated_units: &'a [(String, String)],
}

/// Context for font injection operations.
pub struct FontCtx<'a> {
    pub game_path: &'a Path,
    pub project_root: &'a Path,
    pub font_paths: &'a [PathBuf],
    pub app_data: &'a Path,
}

/// Context for art extraction / listing.
pub struct ArtCtx<'a> {
    pub game_path: &'a Path,
    pub app_data: &'a Path,
    pub game_id: &'a str,
    pub max_files: u32,
}

/// Context for music extraction / listing.
pub struct MusicCtx<'a> {
    pub game_path: &'a Path,
    pub app_data: &'a Path,
    pub game_id: &'a str,
    pub max_files: u32,
    pub include_voice: bool,
}

// ---------------------------------------------------------------------------
// Data types returned by trait methods
// ---------------------------------------------------------------------------

/// One translatable text unit extracted from game scripts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TextUnit {
    /// Stable identifier for this unit (e.g. hash or label).
    pub id: String,
    /// Original source-language string.
    pub source: String,
    /// Script file the unit was extracted from.
    pub file: String,
    /// Line number in the source file (1-based).
    pub line: u32,
    /// Optional surrounding context (speaker, label, block).
    pub context: Option<String>,
}

/// Summary returned after writing translation files.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslateSnapshot {
    /// Language code that was written.
    pub lang: String,
    /// Number of text units written.
    pub units_written: u32,
    /// Path to the translation output directory.
    pub tl_dir: String,
}

/// On-disk translation layer status for Reading tools UI (engine-agnostic DTO).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationLayerStatus {
    pub active: bool,
    pub lang: Option<String>,
    pub lines_mapped: u32,
    pub has_pack: bool,
}

impl TranslationLayerStatus {
    pub fn inactive() -> Self {
        Self {
            active: false,
            lang: None,
            lines_mapped: 0,
            has_pack: false,
        }
    }
}

/// Metadata for a registered host runtime / SDK that cores can match against.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeInfo {
    pub id: String,
    pub label: String,
    pub path: PathBuf,
    pub version: Option<String>,
}

#[derive(Default)]
pub struct CharacterScan {
    pub characters: Vec<crate::db::GameCharacter>,
    pub script_length: Option<renpy::ScriptLengthEstimate>,
}

/// Engine-specific plugin surface.
pub trait EngineCore: Send + Sync {
    fn id(&self) -> Engine;
    fn label(&self) -> &'static str;
    fn capabilities(&self) -> CoreCapabilities;

    /// Detection score; 0 = no match. Highest wins.
    fn detect_score(&self, path: &Path) -> i32;

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<SpawnedProcess, String>;

    fn launch_env_extras(&self, opts: &FeatureOpts) -> HashMap<String, String>;

    fn prepare_sandbox(&self, sandbox_root: &Path) -> Result<(), String>;

    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf>;

    /// Folders inside the game where a sandboxed title may write, because its engine saves
    /// there. Keep this as narrow as the engine allows. The default is the whole folder, for
    /// engines that save next to their program.
    fn writable_dirs(&self, game_path: &Path) -> Vec<PathBuf> {
        vec![game_path.to_path_buf()]
    }

    /// Whether a file, named by its path in the title's folder, is a save or a log that the engine
    /// keeps outside `writable_dirs`' own save folders. Such a file may change without the reader
    /// being asked about the title again, so never say yes to anything the engine runs.
    fn changes_while_playing(&self, _name: &str) -> bool {
        false
    }

    /// Folders of the title that only hold the game's own scripts and data, by their own names. A
    /// file there never counts as one of the engine's logs.
    fn script_folders(&self, _title: &Path) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Whether this title changes its own files as part of the story. With its sandbox on, it then
    /// runs from a private copy that it can change. `has_one` says that it already did. See
    /// `private_copy`.
    fn needs_own_copy(&self, _game_path: &Path, _has_one: bool) -> bool {
        false
    }

    /// Whether a file, named by its path from the project root, may stay changed in a title's
    /// private copy. Every other file is put back before the title opens, so never say yes to
    /// anything that the engine, its runtime or the system would run.
    fn is_story_file(&self, _name: &str) -> bool {
        false
    }

    /// Whether a folder beside the saves, by its name, only holds what the engine makes again by
    /// itself, such as compiled shaders. It is left behind when the saves move.
    fn makes_folder_again(&self, _name: &str) -> bool {
        false
    }

    /// Whether a file, named by its path in the title's folder, is one the engine makes again by
    /// itself, such as a compiled script. `is_there` tells what else the title holds. An update may
    /// delete such a file with the old version, so never say yes to anything of the reader's.
    fn makes_file_again(&self, _name: &str, _is_there: &dyn Fn(&str) -> bool) -> bool {
        false
    }

    /// Whether a file right beside the game, by its name, is a save. Asked by engines whose
    /// `save_dirs` include the title's own folder, where everything else belongs to the game.
    fn is_save_beside_game(&self, _name: &str) -> bool {
        false
    }

    /// Whether a file in a save folder, by its name, can hold something of the reader's.
    fn holds_progress(&self, name: &str) -> bool {
        !name.to_ascii_lowercase().ends_with(".log")
    }

    /// Whether the engine keeps copies of the same slots in all of its save folders and opens the
    /// newest one. For the other engines, each folder has saves of its own.
    fn mirrors_saves(&self) -> bool {
        false
    }

    /// Whether a file in a save folder, by its name, is a slot to show the reader.
    fn is_slot_file(&self, _name: &str) -> bool {
        false
    }

    /// Original slot identifier for a backup, for display only.
    fn backup_slot_id(&self, _name: &str) -> Option<String> {
        None
    }

    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot>;

    /// Whether the engine would first ask the reader about the save in this slot, such as one from
    /// another computer. Many games can't show that question while they start.
    fn asks_before_loading(&self, _ctx: &SaveCtx<'_>, _slot_id: &str) -> bool {
        false
    }

    /// Env vars to resume a given slot (e.g. RENPY_AUTO_LOAD).
    fn slot_launch_env(&self, slot_id: &str) -> HashMap<String, String>;

    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)>;

    fn discover_version(&self, path: &Path) -> Option<String>;

    /// Whether the install ships protected/encrypted archives that VNCove intentionally does not decrypt.
    fn has_protected_archives(&self, _path: &Path) -> bool {
        false
    }

    // -- Phase A0 expansion: translate / fonts / art / runtime --

    /// Resolve the project root for SDK-style launches (e.g. parent of `game/`).
    fn project_root(&self, install_path: &Path) -> Result<PathBuf, String> {
        Ok(install_path.to_path_buf())
    }

    /// Pick the best registered host runtime for a detected game version, and never an older one
    /// than the title was last played on.
    fn match_host_runtime(
        &self,
        _detected_version: Option<&str>,
        _last_played_on: Option<&str>,
        _registered: &[RuntimeInfo],
    ) -> Option<PathBuf> {
        None
    }

    /// Extract translatable text units from game scripts.
    fn extract_text_units(&self, _ctx: &TranslateCtx<'_>) -> Result<Vec<TextUnit>, String> {
        Err("Translation is not supported for this engine.".into())
    }

    /// Write translated strings into the game's translation layer.
    fn apply_translation(&self, _ctx: &TranslateCtx<'_>) -> Result<TranslateSnapshot, String> {
        Err("Translation is not supported for this engine.".into())
    }

    /// Remove / disable a previously applied translation.
    fn disable_translation(&self, _ctx: &TranslateCtx<'_>) -> Result<(), String> {
        Err("Translation is not supported for this engine.".into())
    }

    /// Re-enable a previously written translation pack without re-applying units.
    fn re_enable_translation(
        &self,
        _game_path: &Path,
        _lang: Option<&str>,
    ) -> Result<TranslateSnapshot, String> {
        Err("Translation is not supported for this engine.".into())
    }

    /// Status of the on-disk translation layer for Reading tools UI.
    fn translation_layer_status(&self, _game_path: &Path) -> TranslationLayerStatus {
        TranslationLayerStatus::inactive()
    }

    /// Inject font files into the game project.
    fn apply_fonts(&self, _ctx: &FontCtx<'_>) -> Result<(), String> {
        Err("Font injection is not supported for this engine.".into())
    }

    /// Remove previously injected fonts.
    fn disable_fonts(&self, _ctx: &FontCtx<'_>) -> Result<(), String> {
        Err("Font injection is not supported for this engine.".into())
    }

    /// Whether the fonts layer is currently active for this install.
    fn fonts_layer_active(&self, _game_path: &Path) -> bool {
        false
    }

    /// Extract art assets from game archives / loose files into the gallery.
    fn extract_art(&self, _ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String> {
        Err("Art gallery is not supported for this engine.".into())
    }

    /// List previously extracted gallery images.
    fn list_art(&self, _ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String> {
        Err("Art gallery is not supported for this engine.".into())
    }

    /// Extract music/soundtrack assets from game archives / loose files into the music shelf.
    fn extract_music(&self, _ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
        Err("Music extraction is not supported for this engine.".into())
    }

    /// List previously extracted music shelf tracks.
    fn list_music(&self, _ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
        Err("Music extraction is not supported for this engine.".into())
    }

    /// Identify a former scan row consolidated into a named speaker on re-scan.
    fn former_speaker_target<'a>(&self, _old: &'a crate::db::GameCharacter) -> Option<&'a str> {
        None
    }

    /// Read the cast out of the game's own files. `extra_image_roots` are additional
    /// folders (e.g. the extracted Art Shelf) to search for portraits; `portrait_cache` is
    /// where portraits packed in game archives may be copied.
    fn extract_characters(
        &self,
        _ctx: &SaveCtx<'_>,
        _extra_image_roots: &[PathBuf],
        _portrait_cache: Option<&Path>,
    ) -> Result<Vec<crate::db::GameCharacter>, String> {
        Err("Scanning game files for characters is not supported for this engine.".into())
    }

    /// Save files that can change a cached character scan without an app launch.
    fn character_save_files(&self, _ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        Vec::new()
    }

    /// Report work within a scan phase. A zero total means the amount of work is unknown.
    fn extract_characters_with_progress(
        &self,
        ctx: &SaveCtx<'_>,
        extra_image_roots: &[PathBuf],
        portrait_cache: Option<&Path>,
        _report: &dyn Fn(&str, usize, usize),
    ) -> Result<CharacterScan, String> {
        Ok(CharacterScan {
            characters: self.extract_characters(ctx, extra_image_roots, portrait_cache)?,
            script_length: self.estimate_script_length(ctx.game_path).ok().flatten(),
        })
    }

    /// Estimate total story length from the game's own script. `Ok(None)` means the engine
    /// can read scripts but this game has no readable story text.
    fn estimate_script_length(
        &self,
        _game_path: &Path,
    ) -> Result<Option<renpy::ScriptLengthEstimate>, String> {
        Err("Estimating length from game scripts is not supported for this engine.".into())
    }
}

/// Run detect across all registered cores.
pub fn detect_engine(path: &Path) -> Engine {
    detect(path)
}

/// Peek a zip for engine markers without extracting.
pub fn detect_engine_zip(zip_path: &Path) -> Engine {
    detect_zip(zip_path)
}
