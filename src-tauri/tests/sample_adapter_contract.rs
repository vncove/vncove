//! Contract tests for a sample custom engine adapter.
//!
//! They back what `docs/ENGINE_MODULES.md` says about adding an engine.
//!
//! Everything here lives under `tests/`, so it is a separate crate that sees only VNCove's
//! public API and is never compiled into the app. The sample adapter cannot become a
//! user-visible engine or change detection for real titles.
//!
//! What these tests show:
//!
//! 1. An adapter can be written against `EngineCore` with only the required methods plus one
//!    optional capability, without touching any file under `src/`. It cannot be *registered*
//!    that way: the registry is a fixed array plus a `match` on the closed `Engine` enum.
//!    `registry_is_closed_to_the_sample_adapter` pins that limitation.
//! 2. The adapter's one capability (`music_extractor`) works through the shared Music Shelf
//!    storage, and its catalog entry serializes to `fixtures/sample_adapter_core_info.json`.
//!    The frontend tests in `src/pages/*.capabilities.test.tsx` render the unchanged pages
//!    from that same file.
//! 3. Every optional method an adapter leaves alone returns its disabled default, and an
//!    adapter that sets no capability reports `CoreCapabilities::placeholder()`.
#![allow(clippy::disallowed_methods, reason = "makes and checks its own files")]

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use tauri_app_lib::cores::host::SpawnedProcess;
use tauri_app_lib::containment::Containment;
use tauri_app_lib::cores::{
    self, ArtCtx, CoreCapabilities, CoreInfo, EngineCore, FeatureOpts, FontCtx, LaunchCtx,
    MusicCtx, SaveCtx, TrackItem, TranslateCtx,
};
use tauri_app_lib::engine::Engine;
use tauri_app_lib::music;
use tauri_app_lib::saves::SaveSlot;

/// A title built with the sample engine has this file in its install folder. Its contents
/// are the title.
const SAMPLE_MARKER: &str = "sample.engine";

const SAMPLE_CORE_INFO: &str = include_str!("fixtures/sample_adapter_core_info.json");

// ---------------------------------------------------------------------------
// The sample adapter: required methods plus one optional capability (Music Shelf).
// ---------------------------------------------------------------------------

struct SampleCore;

static SAMPLE: SampleCore = SampleCore;

impl EngineCore for SampleCore {
    fn id(&self) -> Engine {
        // `Engine` is a closed enum, so an adapter outside the crate has no ID of its own.
        Engine::Other
    }

    fn label(&self) -> &'static str {
        "Sample Engine"
    }

    fn capabilities(&self) -> CoreCapabilities {
        CoreCapabilities {
            music_extractor: true,
            ..CoreCapabilities::placeholder()
        }
    }

    fn detect_score(&self, path: &Path) -> i32 {
        if path.join(SAMPLE_MARKER).is_file() {
            150
        } else {
            0
        }
    }

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<SpawnedProcess, String> {
        let launcher = ctx.game_path.join(if cfg!(target_os = "windows") {
            "sample.exe"
        } else {
            "sample.sh"
        });
        if !launcher.is_file() {
            return Err("Could not find the Sample Engine launcher for this platform.".into());
        }
        cores::host::spawn_own(ctx, &launcher, &[], ctx.game_path)
    }

    fn launch_env_extras(&self, _opts: &FeatureOpts) -> HashMap<String, String> {
        HashMap::new()
    }

    fn prepare_sandbox(&self, _sandbox_root: &Path) -> Result<(), String> {
        Ok(())
    }

    fn save_dirs(&self, _ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        Vec::new()
    }

    fn list_slots(&self, _ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        Vec::new()
    }

    fn slot_launch_env(&self, _slot_id: &str) -> HashMap<String, String> {
        HashMap::new()
    }

    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)> {
        match fs::read_to_string(path.join(SAMPLE_MARKER)) {
            Ok(text) if !text.trim().is_empty() => vec![(90, text.trim().to_string())],
            _ => Vec::new(),
        }
    }

    fn discover_version(&self, _path: &Path) -> Option<String> {
        None
    }

    // -- The one optional capability: Music Shelf --

    /// Copies loose audio files from `<install>/music` into the shared Music Shelf folder.
    fn extract_music(&self, ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
        let source = ctx.game_path.join("music");
        let entries = fs::read_dir(&source)
            .map_err(|e| format!("Could not read {}: {e}", source.display()))?;
        let shelf = music::music_dir(ctx.app_data, ctx.game_id);
        fs::create_dir_all(&shelf).map_err(|e| e.to_string())?;

        let limit = match ctx.max_files {
            0 => usize::MAX,
            n => n as usize,
        };
        let mut tracks: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_file() && music::is_audio(path))
            .collect();
        tracks.sort();
        for track in tracks.into_iter().take(limit) {
            if let Some(name) = track.file_name() {
                fs::copy(&track, shelf.join(name)).map_err(|e| e.to_string())?;
            }
        }
        music::list_music(ctx.app_data, ctx.game_id)
    }

    fn list_music(&self, ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
        music::list_music(ctx.app_data, ctx.game_id)
    }
}

// ---------------------------------------------------------------------------
// The bare adapter: required methods only, no capability set.
// ---------------------------------------------------------------------------

struct BareCore;

static BARE: BareCore = BareCore;

impl EngineCore for BareCore {
    fn id(&self) -> Engine {
        Engine::Other
    }

    fn label(&self) -> &'static str {
        "Bare Engine"
    }

    fn capabilities(&self) -> CoreCapabilities {
        CoreCapabilities::placeholder()
    }

    fn detect_score(&self, _path: &Path) -> i32 {
        0
    }

    fn launch(&self, _ctx: &LaunchCtx<'_>) -> Result<SpawnedProcess, String> {
        Err("The Bare Engine has no launcher.".into())
    }

    fn launch_env_extras(&self, _opts: &FeatureOpts) -> HashMap<String, String> {
        HashMap::new()
    }

    fn prepare_sandbox(&self, _sandbox_root: &Path) -> Result<(), String> {
        Ok(())
    }

    fn save_dirs(&self, _ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        Vec::new()
    }

    fn list_slots(&self, _ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        Vec::new()
    }

    fn slot_launch_env(&self, _slot_id: &str) -> HashMap<String, String> {
        HashMap::new()
    }

    fn discover_titles(&self, _path: &Path) -> Vec<(i32, String)> {
        Vec::new()
    }

    fn discover_version(&self, _path: &Path) -> Option<String> {
        None
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// A sample-engine install: the marker file, two tracks and a file that is not audio.
fn sample_install(root: &Path) -> PathBuf {
    let install = root.join("SampleGame");
    let music_dir = install.join("music");
    fs::create_dir_all(&music_dir).unwrap();
    fs::write(install.join(SAMPLE_MARKER), "Sample Story\n").unwrap();
    fs::write(music_dir.join("01_main_theme.ogg"), vec![0u8; 80_000]).unwrap();
    fs::write(music_dir.join("02_ending.mp3"), vec![0u8; 90_000]).unwrap();
    fs::write(music_dir.join("credits.txt"), "not a track").unwrap();
    install
}

/// The catalog entry the registry would build for a core (same mapping as `catalog()`).
fn core_info(core: &dyn EngineCore) -> CoreInfo {
    CoreInfo {
        id: core.id().as_str().to_string(),
        label: core.label().to_string(),
        capabilities: core.capabilities(),
    }
}

fn caps_json(caps: &CoreCapabilities) -> Value {
    serde_json::to_value(caps).unwrap()
}

/// Names of the capability flags that are set.
fn enabled_flags(caps: &CoreCapabilities) -> BTreeSet<String> {
    caps_json(caps)
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, value)| value.as_bool() == Some(true))
        .map(|(name, _)| name.clone())
        .collect()
}

fn flags(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| name.to_string()).collect()
}

fn assert_unsupported<T>(result: Result<T, String>, method: &str, core: &dyn EngineCore) {
    match result {
        Ok(_) => panic!("{method} should be disabled for {}", core.label()),
        Err(message) => assert!(
            message.contains("not supported for this engine"),
            "{method} on {} returned an unexpected error: {message}",
            core.label()
        ),
    }
}

/// Every optional `EngineCore` method, checked against its default. Keep this list in step
/// with the trait in `src/cores/mod.rs`: a new optional method needs a line here.
///
/// `implements_music` skips the two Music Shelf methods, the sample adapter's one capability.
fn assert_disabled_defaults(core: &dyn EngineCore, implements_music: bool) {
    let temp = tempfile::tempdir().unwrap();
    let install = temp.path().join("install");
    let app_data = temp.path().join("app_data");
    fs::create_dir_all(&install).unwrap();
    fs::create_dir_all(&app_data).unwrap();
    let who = core.label();

    // Neutral defaults: the install folder is the project root, and no host runtime matches.
    assert_eq!(
        core.project_root(&install),
        Ok(install.clone()),
        "{who}: project_root"
    );
    assert_eq!(
        core.match_host_runtime(Some("1.0"), None, &[]),
        None,
        "{who}: match_host_runtime"
    );

    // Translation
    let translated = [("Hello".to_string(), "Bonjour".to_string())];
    let translate = TranslateCtx {
        game_path: &install,
        project_root: &install,
        target_lang: "fr",
        app_data: &app_data,
        translated_units: &translated,
    };
    assert_unsupported(
        core.extract_text_units(&translate),
        "extract_text_units",
        core,
    );
    assert_unsupported(
        core.apply_translation(&translate),
        "apply_translation",
        core,
    );
    assert_unsupported(
        core.disable_translation(&translate),
        "disable_translation",
        core,
    );
    assert_unsupported(
        core.re_enable_translation(&install, Some("fr")),
        "re_enable_translation",
        core,
    );
    let status = core.translation_layer_status(&install);
    assert!(!status.active, "{who}: translation_layer_status.active");
    assert!(!status.has_pack, "{who}: translation_layer_status.has_pack");
    assert_eq!(status.lang, None, "{who}: translation_layer_status.lang");
    assert_eq!(
        status.lines_mapped, 0,
        "{who}: translation_layer_status.lines_mapped"
    );

    // Fonts
    let font_paths = [install.join("font.ttf")];
    let fonts = FontCtx {
        game_path: &install,
        project_root: &install,
        font_paths: &font_paths,
        app_data: &app_data,
    };
    assert_unsupported(core.apply_fonts(&fonts), "apply_fonts", core);
    assert_unsupported(core.disable_fonts(&fonts), "disable_fonts", core);
    assert!(
        !core.fonts_layer_active(&install),
        "{who}: fonts_layer_active"
    );

    // Art Shelf
    let art = ArtCtx {
        game_path: &install,
        app_data: &app_data,
        game_id: "fallback",
        max_files: 10,
    };
    assert_unsupported(core.extract_art(&art), "extract_art", core);
    assert_unsupported(core.list_art(&art), "list_art", core);

    // Music Shelf
    if !implements_music {
        let music_ctx = MusicCtx {
            game_path: &install,
            app_data: &app_data,
            game_id: "fallback",
            max_files: 10,
            include_voice: false,
        };
        assert_unsupported(core.extract_music(&music_ctx), "extract_music", core);
        assert_unsupported(core.list_music(&music_ctx), "list_music", core);
    }

    // Cast scan and script length
    let fallback_ctx = SaveCtx { game_id: "fallback", game_path: &install, sandboxed: false, app_data: Some(&app_data) };
    assert_unsupported(
        core.extract_characters(&fallback_ctx, &[], None),
        "extract_characters",
        core,
    );
    assert_unsupported(
        core.estimate_script_length(&install),
        "estimate_script_length",
        core,
    );

    // A disabled feature must not leave anything behind.
    assert_eq!(
        fs::read_dir(&install).unwrap().count(),
        0,
        "{who}: install folder touched"
    );
    assert_eq!(
        fs::read_dir(&app_data).unwrap().count(),
        0,
        "{who}: app data touched"
    );
}

// ---------------------------------------------------------------------------
// Claim 1: a sample adapter can register
// ---------------------------------------------------------------------------

#[test]
fn sample_adapter_implements_the_trait_without_editing_shared_code() {
    // The registry stores its adapters as `&'static dyn EngineCore`.
    let core: &'static dyn EngineCore = &SAMPLE;
    let temp = tempfile::tempdir().unwrap();
    let install = sample_install(temp.path());
    let empty = temp.path().join("NotSample");
    fs::create_dir_all(&empty).unwrap();

    assert_eq!(core.label(), "Sample Engine");
    assert_eq!(core.detect_score(&install), 150);
    assert_eq!(core.detect_score(&empty), 0);
    assert_eq!(
        core.discover_titles(&install),
        vec![(90, "Sample Story".to_string())]
    );
    assert_eq!(core.discover_version(&install), None);
    assert!(core.prepare_sandbox(temp.path()).is_ok());

    let save_ctx = SaveCtx {
        game_id: "sample-1",
        game_path: &install,
        sandboxed: false,
        app_data: None,
    };
    assert!(core.save_dirs(&save_ctx).is_empty());
    assert!(core.list_slots(&save_ctx).is_empty());

    // A missing launcher is reported, not spawned.
    let launch = LaunchCtx {
        game_path: &install,
        env: None,
        containment: &Containment::Off,
        opts: FeatureOpts::default(),
    };
    let Err(error) = core.launch(&launch) else {
        panic!("the fixture has no launcher, so launch should fail");
    };
    assert!(error.contains("Sample Engine launcher"), "{error}");
}

/// Known limitation, described in `docs/ENGINE_MODULES.md`: the registry cannot take an
/// adapter it was not compiled with. Lookups resolve through a `match` on the closed `Engine`
/// enum and detection walks a fixed array, so every shared path reaches a built-in adapter.
///
/// If this test fails because the registry gained a registration API, replace it with a test
/// that registers `SAMPLE` and update the guide.
#[test]
fn registry_is_closed_to_the_sample_adapter() {
    let temp = tempfile::tempdir().unwrap();
    let install = sample_install(temp.path());

    // The catalog the frontend reads lists only the built-in adapters.
    assert!(cores::catalog()
        .iter()
        .all(|entry| entry.label != SAMPLE.label()));

    // Looking the sample up by its ID returns the built-in fallback, without its capability.
    let resolved = cores::get(SAMPLE.id());
    assert_eq!(resolved.label(), "Other");
    assert!(!resolved.capabilities().music_extractor);

    // An ID of its own does not exist: it parses to the fallback.
    assert_eq!("sample".parse::<Engine>(), Ok(Engine::Other));
    assert_eq!(cores::get_by_str("sample").label(), "Other");

    // Detection never asks the sample adapter, although it recognizes the folder.
    assert!(SAMPLE.detect_score(&install) > 0);
    assert_eq!(cores::detect(&install), Engine::Other);
    assert_eq!(cores::detect_engine(&install), Engine::Other);
}

// ---------------------------------------------------------------------------
// Claim 2: one optional capability turns on
// ---------------------------------------------------------------------------

#[test]
fn sample_adapter_enables_exactly_one_capability() {
    let placeholder = enabled_flags(&CoreCapabilities::placeholder());
    let sample = enabled_flags(&SAMPLE.capabilities());

    let added: Vec<&String> = sample.difference(&placeholder).collect();
    assert_eq!(added, ["music_extractor"]);
    assert!(placeholder.is_subset(&sample));
}

/// The frontend tests render the unchanged pages from this fixture, so the capability the
/// adapter sets here is the one that turns the control on there.
#[test]
fn sample_adapter_catalog_entry_matches_the_fixture_the_frontend_tests_render() {
    let fixture: Value = serde_json::from_str(SAMPLE_CORE_INFO).unwrap();
    assert_eq!(serde_json::to_value(core_info(&SAMPLE)).unwrap(), fixture);

    // The fixture also parses back into the type the frontend receives.
    let parsed: CoreInfo = serde_json::from_str(SAMPLE_CORE_INFO).unwrap();
    assert!(parsed.capabilities.music_extractor);
}

#[test]
fn sample_adapter_music_capability_fills_the_shared_music_shelf() {
    let core: &dyn EngineCore = &SAMPLE;
    let temp = tempfile::tempdir().unwrap();
    let install = sample_install(temp.path());
    let app_data = temp.path().join("app_data");
    fs::create_dir_all(&app_data).unwrap();
    let ctx = MusicCtx {
        game_path: &install,
        app_data: &app_data,
        game_id: "sample-1",
        max_files: 100,
        include_voice: false,
    };

    // Nothing is listed before extraction.
    assert_eq!(core.list_music(&ctx), Ok(Vec::new()));

    let extracted = core.extract_music(&ctx).expect("extract_music");
    let names: Vec<&str> = extracted.iter().map(|track| track.name.as_str()).collect();
    assert_eq!(names, ["02_ending.mp3", "01_main_theme.ogg"]);
    assert_eq!(extracted[1].title, "Main Theme");
    assert_eq!(extracted[1].format, "ogg");

    // The adapter and the shared storage the `list_game_music` command reads agree.
    assert_eq!(core.list_music(&ctx), Ok(extracted.clone()));
    assert_eq!(music::list_music(&app_data, "sample-1"), Ok(extracted));

    // The game's own files are left alone, and another title's shelf stays empty.
    assert!(install.join("music").join("01_main_theme.ogg").is_file());
    assert_eq!(
        music::list_music(&app_data, "another-title"),
        Ok(Vec::new())
    );
}

// ---------------------------------------------------------------------------
// Claim 3: capability fallback
// ---------------------------------------------------------------------------

#[test]
fn optional_methods_the_sample_adapter_leaves_alone_are_disabled() {
    assert_disabled_defaults(&SAMPLE, true);
}

#[test]
fn every_optional_method_is_disabled_for_an_adapter_that_implements_none() {
    assert_disabled_defaults(&BARE, false);
}

#[test]
fn adapter_that_sets_nothing_reports_placeholder_capabilities() {
    let placeholder = CoreCapabilities::placeholder();
    assert_eq!(caps_json(&BARE.capabilities()), caps_json(&placeholder));

    // The placeholder leaves every feature off. `progress_manual` is the one flag it sets:
    // manual progress tracking needs nothing from the engine.
    assert_eq!(enabled_flags(&placeholder), flags(&["progress_manual"]));

    // The fixture with the sample's one flag cleared is the placeholder again.
    let mut fixture: Value = serde_json::from_str(SAMPLE_CORE_INFO).unwrap();
    fixture["capabilities"]["music_extractor"] = Value::Bool(false);
    assert_eq!(fixture["capabilities"], caps_json(&placeholder));
}

/// The same fallback through the real registry: the built-in adapters that implement no
/// optional feature. Ren'Py is left out because it implements them.
#[test]
fn registered_adapters_without_optional_features_fall_back_to_disabled_defaults() {
    for engine in [
        Engine::Godot,
        Engine::Unity,
        Engine::RpgMaker,
        Engine::KiriKiri,
        Engine::Tyrano,
        Engine::Other,
    ] {
        let core = cores::get(engine);
        let caps = core.capabilities();
        assert!(
            !(caps.translate_batch
                || caps.fonts_layer
                || caps.art_gallery
                || caps.music_extractor
                || caps.character_scan
                || caps.host_runtime_match),
            "{} sets a capability for an optional feature",
            core.label()
        );
        assert_disabled_defaults(core, false);
    }

    // The registered adapters that set nothing report exactly the placeholder.
    for engine in [Engine::KiriKiri, Engine::Tyrano, Engine::Other] {
        let core = cores::get(engine);
        assert_eq!(
            caps_json(&core.capabilities()),
            caps_json(&CoreCapabilities::placeholder()),
            "{}",
            core.label()
        );
    }
}
