# Engine guide

Each game engine has an adapter: a Rust module that knows how to detect the engine, launch its games, find their saves and read their files. Shared code owns the library, process tracking, storage and UI. The frontend reads each adapter's `CoreCapabilities` and shows only the controls that engine supports.

- [Known gaps](#1-known-gaps)
- [What each adapter does](#2-what-each-adapter-does)
- [The `EngineCore` trait](#3-the-enginecore-trait)
- [Add an engine](#4-how-to-create-a-new-engine-module)
- [Add a feature](#5-how-to-add-a-feature)

## 1. Known gaps

- **Unity:** finding saves is unreliable. A game can run while VNCove finds none of its saves.
- **Godot:** a source project needs a `run.sh` wrapper for the installed runtime.
- **RPG Maker MV and MZ:** browser exports under `www/` can't launch. Batch import of an MV game’s own folder takes `www` and misses the program. Launching and saves in native builds are unconfirmed, and on a Mac those builds run only with the sandbox off.
- **TyranoScript:** browser packages can't launch, and saves aren't found.
- **KiriKiri/KAG:** on macOS and Linux, playing needs a Windows runtime such as Wine. Saves aren't found.
- **App bundles:** an app bundle inside a game's folder is opened before a `run.sh` beside it.
- **Wine and CrossOver:** they can't be sandboxed, so a title that needs them opens only with its sandbox off.

The [threat model](THREAT_MODEL.md) says what the sandbox blocks. The [roadmap](ROADMAP.md) lists what is planned for each engine.

## 2. What each adapter does

### 1. Ren'Py Module (`src-tauri/src/cores/renpy/`)
- **Status**: Main focus, with every reading tool
- **Detection**:
  - Scores filesystem markers: `game/`, `.rpa` archives, `renpy/` directory, `.rpy` / `.rpyc` scripts, and macOS app bundles (`Contents/Resources/autorun/game`).
  - The registry’s `detect_zip` scans archive entry paths for instant preview before full import.
- **Execution & Rehosting**:
  - Native launch of `.app` bundles and the build’s own launcher script (`renpy.sh` or `<game>.sh`), with executable permissions repaired.
  - **SDK rehosting**: Runs a Windows Ren'Py game on macOS without Wine, and a macOS game on Windows, by matching the game's engine version with a registered Ren'Py SDK (`renpy_sdk` catalog).
  - The version comes from the engine in the game, `renpy/vc_version.py`. If that names none, as in 8.0 and older 7 releases, it comes from `game/script_version.txt`. When both name one, the engine wins, because the game really runs on it.
  - An SDK's own version comes from its `renpy/vc_version.py` or `renpy/__init__.py`, and from its folder's name only if neither has one.
  - An SDK matches with the same major version and the closest minor one. Ren'Py 7 (Python 2) and 8 (Python 3) are never exchanged automatically. A title never moves by itself to an older SDK of its series than it last ran on, because that may not load its saves. A pinned SDK always wins.
  - Cross-platform Wine fallback if no matching host SDK is registered.
- **Saves & Resume**:
  - Resolves title-specific save candidates using the configured save directory or install name, plus per-title sandbox and in-tree locations.
  - Scans save slots, loads screenshot thumbnails, extracts save timestamps, and parses slot metadata.
  - Generates auto-resume environment variables (`RENPY_AUTO_LOAD = "1-1"`).
- **Reading & Asset Tools**:
  - **Translation Workflow** (macOS only): Reads dialogue and menu choices from loose `.rpy` files (`cores/renpy/translate/extract.rs`). It doesn't read `.rpa` archives or `.rpyc` files, so it finds nothing in games that have only those. An installed pack is a JSON map in `game/tl/shelf/` and a script that applies it while the game runs (`cores/renpy/translate/write.rs`).
  - **Dynamic Font Layer**: Injects custom typography into the game directory or active translation layer.
  - **Art Shelf Gallery**: Unpacks `.rpa` archives using embedded RPA index parsers and extracts backgrounds and CG artwork.
  - **Music Shelf**: Extracts soundtrack files for playback (`cores/renpy/music.rs`).
  - **Cast, Routes & Length**: Reads the cast, routes and choices, and an estimated story length from the game's own scripts, including compiled-only packages (`characters.rs`, `routes.rs`, `length.rs`, with `compiled.rs` and `pickle.rs` reading `.rpyc` files).
- **Known limit**: Some Ren'Py games keep their scripts in a folder that isn't called `game`. VNCove inspects them and can open them. Engine detection on import, saves inside that folder, Spark sync, fonts, tweaks, translation and some art lookups don't fully work for them.

### 2. Unity Module (`src-tauri/src/cores/unity/`)
- **Status**: Basic support, with its own adapter
- **Detection**:
  - Identifies `UnityPlayer.dll`, `UnityPlayer.so`, and `UnityPlayer.dylib`.
  - Searches for `*_Data` or `Data/` folders containing `resources.assets`, `level0`, or `app.info`.
  - Inspects macOS `.app` bundles (`Contents/Frameworks/UnityPlayer.dylib` or `Contents/Resources/Data`).
- **Execution**:
  - Native `.app` bundle execution and Windows executable launch (via Wine on macOS when needed).
  - Automated permission repair (`chmod +x`).
  - **Annoyance Overrides**: Passes `-screen-fullscreen 0` when windowed mode is selected.
- **Saves**:
  - Parses `app.info` to extract `Company` and `Product` names.
  - Discovers saves in standard Unity `persistentDataPath`:
    - macOS: `~/Library/Application Support/<company>/<product>`
    - Windows: `%USERPROFILE%\AppData\LocalLow\<company>\<product>`
    - Linux: `~/.config/unity3d/<company>/<product>`
    - Sandboxed and in-tree fallbacks (`SaveData/`, `saves/`).
  - Identifies save formats (`.save`, `.sav`, `.dat`, `.json`, `.bin`).
- **Title Discovery**: Extracted from `app.info` product name with app bundle name fallback.

### 3. Godot Module (`src-tauri/src/cores/godot/`)
- **Status**: Basic support, with its own adapter
- **Detection**:
  - Detects `project.godot`, `project.binary`, and root `*.pck` package archives.
  - Inspects macOS `.app` bundles for embedded `.pck` files in `Contents/Resources/`.
- **Execution**:
  - Native launch of macOS binaries and generic Unix shell wrappers (`start.sh`, `launch.sh`, `run.sh`).
  - Windows executable launch via Wine fallback on macOS.
  - Automated permission repair.
- **Saves**:
  - Extracts the Godot project name from `project.godot` (`config/name=`) or `.pck` stem.
  - Discovers saves in Godot's standard `user://` directories:
    - macOS: `~/Library/Application Support/Godot/app_userdata/<project_name>`
    - Windows: `%APPDATA%/Godot/app_userdata/<project_name>`
    - Linux: `~/.local/share/godot/app_userdata/<project_name>`
    - Sandboxed and in-tree fallbacks (`user/`, `saves/`).
  - Identifies save formats (`.save`, `.dat`, `.json`, `.cfg`, `.bin`).
- **Title & Version Discovery**:
  - Title parsed directly from `project.godot` `config/name`.
  - Version extracted from `project.godot` `config/version`.

### 4. RPG Maker Module (`src-tauri/src/cores/placeholder/`)
- **Status**: Basic support, through the shared placeholder adapter
- **Detection**: Looks for `data/System.json`, `js/rpg_core.js` (each also under `www/`), `js/rmmz_core.js`, `Game.rpgproject`, `Game.ini` and `RPG_RT.ini`.
- **Execution**: Spawns native launcher or Windows executable via Wine.
- **Saves**: Discovers saves in `save/` and `www/save/` (`.rpgsave`, `.save`, `.json`).
- **Title Discovery**: Reads `gameTitle` from `data/System.json`, or from `www/data/System.json` in a web export. A blank `gameTitle` falls back to the folder's name, and `Game.ini` and `RPG_RT.ini` aren't read for a title.

### 5. KiriKiri Module (`src-tauri/src/cores/placeholder/`)
- **Status**: Basic support, through the shared placeholder adapter
- **Detection**: Looks for `*.xp3` archives in the game's folder or its `data` folder, and for KiriKiri's own programs, such as `krkr.exe`.
- **Execution**: Generic host process execution with Wine fallback.

### 6. Tyrano / TyranoBuilder Module (`src-tauri/src/cores/placeholder/`)
- **Status**: Basic support, through the shared placeholder adapter
- **Detection**: Looks for `data/scenario/*.ks`, a `tyrano` folder or `data/system/Config.tjs`.
- **Execution**: Generic host process execution with Wine fallback.

### 7. Other / Fallback Core (`src-tauri/src/cores/placeholder/`)
- **Status**: Generic fallback
- **Detection**: Default low-precedence catch-all (score: 1).
- **Execution**: Spawns detected executables with permission fixes.

Every adapter starts programs through `cores::host::spawn`, which applies the title’s sandbox or refuses to start it. On macOS an approved game’s quarantine flag is removed just before launch. See the [threat model](THREAT_MODEL.md).

---

## 3. The `EngineCore` trait

All adapters implement the `EngineCore` trait defined in [`src-tauri/src/cores/mod.rs`](../src-tauri/src/cores/mod.rs). The listing below is abridged; the source file is authoritative.

```rust
pub trait EngineCore: Send + Sync {
    /// Engine identifier enum.
    fn id(&self) -> Engine;

    /// Human-friendly display label (e.g., "Ren'Py", "Unity", "Godot").
    fn label(&self) -> &'static str;

    /// Feature flags for UI capability gating.
    fn capabilities(&self) -> CoreCapabilities;

    /// Detection score for game directory inspection (0 = no match; highest wins).
    fn detect_score(&self, path: &Path) -> i32;

    /// Spawns the game executable with appropriate host or Wine parameters.
    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<SpawnedProcess, String>;

    /// Engine-specific environment variables for launch.
    fn launch_env_extras(&self, opts: &FeatureOpts) -> HashMap<String, String>;

    /// Prepares sandbox directory trees if sandboxed execution is active.
    fn prepare_sandbox(&self, sandbox_root: &Path) -> Result<(), String>;
    fn makes_folder_again(&self, name: &str) -> bool;
    fn asks_before_loading(&self, ctx: &SaveCtx<'_>, slot_id: &str) -> bool;

    /// Lists standard and in-tree save directories for this game, the one in use first.
    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf>;

    // Which files are the reader's. See "Saves" below.
    fn is_save_beside_game(&self, name: &str) -> bool;
    fn holds_progress(&self, name: &str) -> bool;
    fn mirrors_saves(&self) -> bool;
    fn makes_file_again(&self, name: &str, is_there: &dyn Fn(&str) -> bool) -> bool;

    /// Scans save directories and extracts individual save slots.
    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot>;

    /// Environment variables required to quick-resume a specific save slot.
    fn slot_launch_env(&self, slot_id: &str) -> HashMap<String, String>;

    /// Discovers candidate game titles with confidence weighting.
    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)>;

    /// Discovers game version strings from engine manifests.
    fn discover_version(&self, path: &Path) -> Option<String>;

    // --- Optional Feature Hooks (Default implementations provided) ---

    /// Resolves project root directory for SDK launches.
    fn project_root(&self, install_path: &Path) -> Result<PathBuf, String>;

    /// Matches host SDK runtime for cross-platform execution.
    fn match_host_runtime(&self, version: Option<&str>, last_played_on: Option<&str>, sdks: &[RuntimeInfo]) -> Option<PathBuf>;

    /// Extracts translatable text strings from game scripts.
    fn extract_text_units(&self, ctx: &TranslateCtx<'_>) -> Result<Vec<TextUnit>, String>;

    /// Compiles translated strings into the game's translation layer.
    fn apply_translation(&self, ctx: &TranslateCtx<'_>) -> Result<TranslateSnapshot, String>;

    /// Disables active translation without deleting original files.
    fn disable_translation(&self, ctx: &TranslateCtx<'_>) -> Result<(), String>;

    /// Re-enables a previously compiled translation pack.
    fn re_enable_translation(&self, root: &Path, lang: Option<&str>) -> Result<TranslateSnapshot, String>;

    /// Queries on-disk status of translation files.
    fn translation_layer_status(&self, root: &Path) -> TranslationLayerStatus;

    /// Loads active translation key-value mappings.
    fn load_translation_map(&self, root: &Path, lang: &str) -> HashMap<String, String>;

    /// Injects custom font files into the game directory.
    fn apply_fonts(&self, ctx: &FontCtx<'_>) -> Result<(), String>;

    /// Removes injected font overrides.
    fn disable_fonts(&self, ctx: &FontCtx<'_>) -> Result<(), String>;

    /// Checks if a custom font layer is currently active.
    fn fonts_layer_active(&self, root: &Path) -> bool;

    /// Extracts gallery artwork from game archives.
    fn extract_art(&self, ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String>;

    /// Lists extracted gallery images.
    fn list_art(&self, ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String>;

    /// Extracts soundtrack files into the Music Shelf.
    fn extract_music(&self, ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String>;

    /// Lists previously extracted Music Shelf tracks.
    fn list_music(&self, ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String>;

    /// Reads the cast out of the game's own files.
    fn extract_characters(
        &self,
        game_path: &Path,
        game_id: &str,
        extra_image_roots: &[PathBuf],
        portrait_cache: Option<&Path>,
    ) -> Result<Vec<GameCharacter>, String>;

    /// Estimates total story length from the game's own script.
    fn estimate_script_length(&self, game_path: &Path) -> Result<Option<ScriptLengthEstimate>, String>;
}
```

### Saves

Every feature that touches saves gets a title's save folders from `saves::places` in [`src-tauri/src/saves/places.rs`](../src-tauri/src/saves/places.rs), which asks the adapter's `save_dirs`. Listing, History, backup, restore, export, import, updates, the sandbox switch and Spark sync all go through it, so don't look for save folders anywhere else.

- `save_dirs` names every folder that may hold saves in any layout of the engine, also ones that don't exist yet.
- `is_save_beside_game` picks the saves out of the title's own folder, for engines that write them there, such as RPG Maker VX Ace.
- `holds_progress` says whether a file in a save folder can be the reader's. By default only logs aren't.
- `mirrors_saves` is for engines that keep copies of the same slots in several folders and open the newest, as Ren'Py does.
- `makes_file_again` names files that an update may delete with the old version. Never include anything of the reader's.
- `needs_own_copy` is for games that change their own files as part of the story. In the sandbox, such a title runs from a private copy (`src-tauri/src/private_copy.rs`), and `is_story_file` names the files whose changes stay in it. Name only plain data that the engine never runs: every other file is put back before each launch. `has_one` says that the title already runs from a copy, so that it keeps it.
- `script_folders` names the folders that hold only the game's own scripts and data. A file there never counts as an engine log.

The reader may have played a title before VNCove installed it, in a folder no adapter knows. So an update backs up every file whose contents are neither in the new version nor in a backup, whatever it's called, and keeps the old version if that is more than 1,000 files or 1 GB. Files of up to 64 bytes only count as the same at the same path, since a marker for an ending can be empty. Only where both versions have a different file at the same path does VNCove guess: the old one is backed up if it changed since the install or seems to be a save by its name, type or folder (`src-tauri/src/saves/likely.rs`).

A new engine or save layout needs a row in `src-tauri/src/saves/tests/journey.rs`. That test takes each layout through play, updates, the sandbox switch, export, import and restore, and fails if any save is lost.

### Capability flags

`CoreCapabilities` currently has these flags. The frontend shows a control only when its flag is set.

| Flag | Enables |
| --- | --- |
| `saves_supported` | Save Manager, backup and restore |
| `continue_supported` | Continue from the latest playable slot |
| `load_slot_supported` | Launching straight into a chosen slot |
| `runtime_pin` | Pinning a specific runtime for a title |
| `a11y_tts` | Per-title text-to-speech toggle |
| `override_annoyances` | Launch overrides such as forced windowed mode |
| `progress_dialogue` | Progress derived from dialogue seen (declared; no frontend control reads it yet) |
| `progress_manual` | Manual progress tracking (declared; no frontend control reads it yet) |
| `host_runtime_match` | Matching a host SDK to the detected engine version |
| `translate_batch` | Batch translation workflow |
| `fonts_layer` | Custom font layer |
| `art_gallery` | Art Shelf |
| `music_extractor` | Music Shelf |
| `character_scan` | Reading the cast from the game's own files |

Ren'Py sets every flag except `progress_dialogue`, and `translate_batch` only on macOS. Unity and Godot set `saves_supported`, `override_annoyances` and `progress_manual`. RPG Maker sets `saves_supported` and `progress_manual`. The other placeholder engines set only `progress_manual`.

---

## 4. How to Create a New Engine Module

An engine is a Rust adapter compiled into VNCove. VNCove doesn't load plugins or custom engine profiles at run time. A new engine needs a stable ID. A new package format for an engine VNCove already knows can use that engine's ID and extend its adapter.

Registering a new engine means editing a few shared files, which the steps below list: the registry is a fixed array and a `match` on the `Engine` enum, and some frontend controls read a static table in `src/utils/engine.ts`. An engine missing from that table can't start its first extraction in the Music Shelf. The [sample contract test](../src-tauri/tests/sample_adapter_contract.rs) shows an adapter that uses only the public API, and pins these limits.

Start small. Add detection and launch, then enable save and reading capabilities one at a time. Use existing trait methods and normalized results where possible. Share renderer, process, and filesystem helpers across engines while keeping package parsing and runtime decisions in their adapters. Introduce a shared trait capability when its contract can be reused, with a default that leaves it disabled for existing adapters.

Before publishing support, verify that detection loses to more specific matches where appropriate, unrelated titles cannot share discovered saves, missing runtimes surface a useful error, and the shared UI hides unsupported actions. Run the same checks against a Ren’Py fixture to catch regressions.

### Step 1: Create the Module Directory
Create a new directory and module file under `src-tauri/src/cores/`:
```bash
mkdir -p src-tauri/src/cores/myengine
touch src-tauri/src/cores/myengine/mod.rs
```

### Step 2: Implement the `EngineCore` Trait
In `src-tauri/src/cores/myengine/mod.rs`:
```rust
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use super::{CoreCapabilities, EngineCore, FeatureOpts, LaunchCtx, SaveCtx};
use crate::cores::host;
use crate::engine::Engine;
use crate::saves::SaveSlot;

pub struct MyEngineCore;

impl EngineCore for MyEngineCore {
    fn id(&self) -> Engine {
        Engine::MyEngine
    }

    fn label(&self) -> &'static str {
        "My Engine"
    }

    fn capabilities(&self) -> CoreCapabilities {
        CoreCapabilities {
            saves_supported: true,
            ..CoreCapabilities::placeholder()
        }
    }

    fn detect_score(&self, path: &Path) -> i32 {
        if path.join("myengine.config").exists() {
            return 120;
        }
        0
    }

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<host::SpawnedProcess, String> {
        let executable = ctx.game_path.join(if cfg!(target_os = "windows") {
            "myengine.exe"
        } else {
            "myengine"
        });
        if !executable.is_file() {
            return Err("Could not find the My Engine launcher for this platform.".into());
        }
        host::spawn_with_env(&executable, &[], ctx.game_path, ctx.env)
    }

    fn launch_env_extras(&self, _opts: &FeatureOpts) -> HashMap<String, String> {
        HashMap::new()
    }

    fn prepare_sandbox(&self, _sandbox_root: &Path) -> Result<(), String> {
        Ok(())
    }

    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        vec![ctx.game_path.join("saves")]
    }

    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        let mut slots = Vec::new();
        for dir in self.save_dirs(ctx) {
            for info in crate::saves::list_saves_filtered(&dir, |n| n.ends_with(".sav")) {
                slots.push(SaveSlot {
                    id: format!("s:{}", info.path),
                    game_id: ctx.game_id.to_string(),
                    slot_name: info.name.clone(),
                    file_path: info.path.clone(),
                    screenshot: None,
                    timestamp: crate::saves::mtime_to_rfc3339(info.modified),
                    is_backup: false,
                    display_name: Some(info.name.clone()),
                    kind: "myengine_save".into(),
                    size_bytes: info.size_bytes,
                    play_time_secs: None,
                    load_slot_id: None,
                    save_dir: Some(dir.to_string_lossy().into_owned()),
                });
            }
        }
        slots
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
```

### Step 3: Register in Core Registry
In [`src-tauri/src/cores/mod.rs`](../src-tauri/src/cores/mod.rs):
```rust
pub mod myengine;
```

In [`src-tauri/src/cores/registry.rs`](../src-tauri/src/cores/registry.rs):
```rust
use super::myengine::MyEngineCore;

static MY_ENGINE: MyEngineCore = MyEngineCore;

fn all_cores() -> [&'static dyn EngineCore; 8] {
    [
        &RENPY,
        &GODOT,
        &UNITY,
        &MY_ENGINE,
        &PLACEHOLDER_RPG,
        &PLACEHOLDER_KIRIKIRI,
        &PLACEHOLDER_TYRANO,
        &PLACEHOLDER_OTHER,
    ]
}

pub fn get(id: Engine) -> &'static dyn EngineCore {
    match id {
        Engine::MyEngine => &MY_ENGINE,
        // ...
    }
}
```

### Step 4: Register Engine Enum Variant (if new engine ID)
If adding a distinct engine identifier, add it to [`src-tauri/src/engine/mod.rs`](../src-tauri/src/engine/mod.rs):
```rust
pub enum Engine {
    RenPy,
    RpgMaker,
    Unity,
    KiriKiri,
    Tyrano,
    Godot,
    #[serde(rename = "myengine")]
    MyEngine,
    Other,
}
```
Update the serialized ID, `as_str()`, and `FromStr` implementations in `engine/mod.rs`. Also add an arm that returns `0` for the new variant to `detect_score_for` in [`src-tauri/src/cores/placeholder/mod.rs`](../src-tauri/src/cores/placeholder/mod.rs). That `match` covers every `Engine` variant, so the build fails without it. Keep the ID stable for existing library rows. For ZIP import, add corresponding entry markers to `detect_zip` in the registry and test both folder and ZIP detection.

### Step 5: Update Frontend Engine Registry & Capabilities
In [`src/types.ts`](../src/types.ts):
```typescript
export type EngineId =
  | 'renpy'
  | 'rpgmaker'
  | 'unity'
  | 'kirikiri'
  | 'tyrano'
  | 'godot'
  | 'myengine'
  | 'other';
```
The `engine` field of `Game` in the same file repeats this list. Add the ID there too.

In [`src/utils/engine.ts`](../src/utils/engine.ts):
- Add display label to `ENGINE_LABELS`.
- Add ID to `DEFAULT_ENGINE_ORDER`.
- Define fallback capability flags in `capsForEngine()`. The Music Shelf page, the featured card and the launch overlay read these flags instead of the adapter's, so they must match what the adapter reports.

In [`src/pages/GameDetail.tsx`](../src/pages/GameDetail.tsx), add the ID to the engine list in the edit dialog so the engine can be chosen by hand.

### Step 6: Add Tests & Verify
- Add unit tests for detection and save discovery in `myengine/mod.rs`.
- Update `test_catalog_contains_all_supported_engines` in `src-tauri/src/cores/registry.rs`, which asserts the number and order of adapters, and add coverage there and in `src/utils/engine.test.ts`.
- Run full verification:
  ```bash
  npm run test:verify
  ```

---

## 5. How to add a feature

This example adds a made-up `credits_reader` capability, which reads a game's credits.

1. **Add the flag.** In `src-tauri/src/cores/mod.rs`, extend `CoreCapabilities`, and set the new field in `CoreCapabilities::placeholder()` and the other constructors:
   ```rust
   pub struct CoreCapabilities {
       // ... existing flags
       pub credits_reader: bool,
   }
   ```

2. **Add a trait method** to `EngineCore` in the same file. The default leaves the feature off for every other engine:
   ```rust
   pub trait EngineCore: Send + Sync {
       // ...
       fn read_credits(&self, _game_path: &Path) -> Result<Vec<String>, String> {
           Err("Reading credits is not supported for this engine.".into())
       }
   }
   ```

3. **Implement it** only in the engines that support it, such as `cores/renpy/`.

4. **Add a Tauri command** in `src-tauri/src/lib.rs` that gets the adapter through `cores::get(engine)`:
   ```rust
   #[tauri::command]
   fn read_game_credits(game_id: String) -> Result<Vec<String>, String> {
       // find the game in the database, then its engine and folder
       cores::get(engine).read_credits(&game_path)
   }
   ```

5. **Mirror the flag** in `src/types.ts` and `src/utils/engine.ts`, and show the control only when it's set:
   ```tsx
   {caps.credits_reader && <button onClick={handleReadCredits}>Read credits</button>}
   ```

## 6. Testing

```bash
npm run test:verify
```

This runs the TypeScript check, the frontend tests, the Rust tests, Clippy with warnings as errors, and a check that the npm and Rust versions of Tauri match.
