//! Thin placeholder core for non-Ren'Py engines (until real titles land).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{CoreCapabilities, EngineCore, FeatureOpts, LaunchCtx, SaveCtx};
use crate::cores::host;
use crate::engine::Engine;
use crate::game_files::{title_folder, GameFiles};
use crate::saves::SaveSlot;

const RPG_MAKER: PlaceholderCore = PlaceholderCore { engine: Engine::RpgMaker, label: "RPG Maker" };

pub struct PlaceholderCore {
    pub engine: Engine,
    pub label: &'static str,
}

impl EngineCore for PlaceholderCore {
    fn id(&self) -> Engine {
        self.engine.clone()
    }

    fn label(&self) -> &'static str {
        self.label
    }

    fn capabilities(&self) -> CoreCapabilities {
        // RPG Maker can list a conventional save/ folder but no continue/load yet
        if matches!(self.engine, Engine::RpgMaker) {
            CoreCapabilities {
                saves_supported: true,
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
        } else {
            CoreCapabilities::placeholder()
        }
    }

    fn detect_score(&self, path: &Path) -> i32 {
        detect_score_for(self.engine.clone(), path)
    }

    fn launch(&self, ctx: &LaunchCtx<'_>) -> Result<host::SpawnedProcess, String> {
        host::launch_generic(ctx, &[], "title")
    }

    fn launch_env_extras(&self, _opts: &FeatureOpts) -> HashMap<String, String> {
        HashMap::new()
    }

    fn prepare_sandbox(&self, _sandbox_root: &Path) -> Result<(), String> {
        Ok(())
    }

    fn writable_dirs(&self, game_path: &Path) -> Vec<PathBuf> {
        match self.engine {
            // MV and MZ write nowhere else, even if a pack left files of an older version beside the game.
            Engine::RpgMaker if rpg_maker_save_dir(game_path).is_some() => {
                let files = GameFiles::title(game_path);
                let (main, mut dirs) = (rpg_maker_save_dir(game_path), rpg_maker_save_dirs(game_path));
                dirs.retain(|dir| dir != game_path && (main.as_ref() == Some(dir) || files.is_dir(dir)));
                dirs
            }
            _ => vec![game_path.to_path_buf()],
        }
    }

    fn changes_while_playing(&self, name: &str) -> bool {
        // Beside the game only: older RPG Makers keep the game itself in files of the same kind.
        !name.contains('/') && self.is_save_beside_game(name)
    }

    fn is_save_beside_game(&self, name: &str) -> bool {
        let name = name.to_ascii_lowercase();
        let Some((stem, kind)) = name.rsplit_once('.') else { return false };
        match self.engine {
            Engine::RpgMaker => {
                matches!(kind, "rxdata" | "rvdata" | "rvdata2" | "lsd")
                    && stem.strip_prefix("save").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            }
            Engine::Tyrano => kind == "sav",
            _ => false,
        }
    }

    fn save_dirs(&self, ctx: &SaveCtx<'_>) -> Vec<PathBuf> {
        let folder = title_folder(ctx.game_path);
        match self.engine {
            Engine::RpgMaker => rpg_maker_save_dirs(&folder),
            Engine::Tyrano => vec![folder],
            Engine::KiriKiri => vec![folder.join("savedata")],
            _ => Vec::new(),
        }
    }

    fn is_slot_file(&self, name: &str) -> bool {
        let lower = name.to_ascii_lowercase();
        let kinds: &[&str] = match self.engine {
            Engine::KiriKiri => &["kdt", "ksd", "dat"],
            _ => &["rpgsave", "rmmzsave", "save", "json"],
        };
        self.is_save_beside_game(name) || lower.rsplit_once('.').is_some_and(|(_, kind)| kinds.contains(&kind))
    }

    fn list_slots(&self, ctx: &SaveCtx<'_>) -> Vec<SaveSlot> {
        crate::saves::list_plain_slots(super::get(self.engine.clone()), ctx, "other")
    }

    fn slot_launch_env(&self, _slot_id: &str) -> HashMap<String, String> {
        HashMap::new()
    }

    fn discover_titles(&self, path: &Path) -> Vec<(i32, String)> {
        if matches!(self.engine, Engine::RpgMaker) {
            if let Some(title) = rpg_maker_system_title(path) {
                return vec![(100, title)];
            }
            let files = GameFiles::title(path);
            if let Some(title) = INI_FILES.iter().find_map(|name| ini_title(&files.read_small(&path.join(name))?)) {
                return vec![(95, title)];
            }
        }
        Vec::new()
    }

    fn discover_version(&self, _path: &Path) -> Option<String> {
        None
    }
}

/// Where RPG Makers before MV keep the title.
pub(crate) const INI_FILES: [&str; 2] = ["Game.ini", "RPG_RT.ini"];

/// The title in a `Game.ini` or `RPG_RT.ini`.
pub(crate) fn ini_title(bytes: &[u8]) -> Option<String> {
    let text = ini_text(bytes);
    let mut in_own_section = false;
    let mut titles = text.lines().filter_map(|line| {
        if let Some(section) = line.trim().strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
            in_own_section = ["game", "rpg_rt"].iter().any(|own| section.trim().eq_ignore_ascii_case(own));
        }
        let (key, value) = line.split_once('=')?;
        ["title", "gametitle"].iter().any(|k| key.trim().eq_ignore_ascii_case(k)).then(|| (in_own_section, value.trim()))
    });
    // Another section can have a title for something else, such as the window.
    let first = titles.next()?;
    let (_, title) = if first.0 { first } else { titles.find(|(own, _)| *own).unwrap_or(first) };
    // A letter that couldn't be read would only name the game wrongly.
    (!title.is_empty() && !title.contains('\u{fffd}')).then(|| title.to_string())
}

/// These files don't say how they are encoded. Newer ones are Unicode. Older ones have the code page
/// of the computer they were made on: Japanese if it reads as kana, or else a western one if its
/// special letters stand alone. Anything else keeps its unreadable letters.
fn ini_text(bytes: &[u8]) -> String {
    use encoding_rs::{Encoding, SHIFT_JIS, WINDOWS_1252};
    if let Some((encoding, _)) = Encoding::for_bom(bytes) {
        return encoding.decode(bytes).0.into_owned();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_string();
    }
    let (japanese, _, failed) = SHIFT_JIS.decode(bytes);
    let has_kana = japanese.contains(|c| ('\u{3041}'..='\u{30ff}').contains(&c));
    if !failed && has_kana && !japanese.contains(|c| ('\u{ff61}'..='\u{ff9f}').contains(&c)) {
        return japanese.into_owned();
    }
    let stands_alone = |pair: &[u8]| pair[0].is_ascii() || pair[1].is_ascii();
    if bytes.windows(2).all(stands_alone) && bytes.iter().all(|b| b.is_ascii() || *b >= 0xc0) {
        return WINDOWS_1252.decode(bytes).0.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

/// Candidate directories where an RPG Maker MV/MZ project keeps `data/` and `js/`.
/// Desktop builds use the install root; macOS NW.js app bundles store the project under
/// `Contents/Resources/app.nw`.
fn rpg_maker_content_roots(path: &Path) -> Vec<PathBuf> {
    let mut roots = vec![path.to_path_buf()];
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("app"))
    {
        roots.push(path.join("Contents").join("Resources").join("app.nw"));
    }
    roots
}

/// Where an RPG Maker MV or MZ game saves: always `save`, beside its `js`.
fn rpg_maker_save_dir(path: &Path) -> Option<PathBuf> {
    let files = GameFiles::title(path);
    rpg_maker_content_roots(path)
        .into_iter()
        .flat_map(|root| [root.join("www"), root])
        .find(|root| ["rpg_core.js", "rmmz_core.js"].iter().any(|js| files.is_file(&root.join("js").join(js))))
        .map(|root| root.join("save"))
}

/// Every folder an RPG Maker game may have saves in: its own first, then the other usual ones. Some packs moved the game and left the saves where they were. Before MV, games
/// saved beside their program.
fn rpg_maker_save_dirs(path: &Path) -> Vec<PathBuf> {
    let files = GameFiles::title(path);
    let mut dirs: Vec<_> = rpg_maker_save_dir(path).into_iter().collect();
    let has_old_saves = || files.items(path).iter().any(|item| item.is_file() && RPG_MAKER.is_save_beside_game(&item.name()));
    if ["Game.ini", "RPG_RT.ini", "Game.rpgproject"].iter().any(|name| files.is_file(&path.join(name))) || has_old_saves() {
        dirs.push(path.to_path_buf());
    }
    for root in rpg_maker_content_roots(path) {
        for dir in [root.join("save"), root.join("www").join("save")] {
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
        }
    }
    dirs
}

fn has_rpg_maker_markers(files: &GameFiles, root: &Path) -> bool {
    files.exists(&root.join("www").join("data").join("System.json"))
        || files.exists(&root.join("data").join("System.json"))
        || files.exists(&root.join("Game.rpgproject"))
        || files.exists(&root.join("www").join("js").join("rpg_core.js"))
        || files.exists(&root.join("js").join("rmmz_core.js"))
        || files.exists(&root.join("js").join("rpg_core.js"))
        || files.exists(&root.join("Game.ini"))
        || files.exists(&root.join("RPG_RT.ini"))
}

/// The `gameTitle` an RPG Maker MV/MZ project stores in `System.json`. Desktop builds keep
/// `data/` in the install root; web and mobile exports keep it under `www/`; macOS app
/// bundles keep it under `Contents/Resources/app.nw/`.
fn rpg_maker_system_title(path: &Path) -> Option<String> {
    let files = GameFiles::title(path);
    rpg_maker_content_roots(path)
        .iter()
        .flat_map(|root| [root.join("data"), root.join("www").join("data")])
        .find_map(|data| {
            let text = String::from_utf8(files.read_small(&data.join("System.json"))?).ok()?;
            let system: serde_json::Value =
                serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()?;
            let title = system.get("gameTitle")?.as_str()?.trim();
            (!title.is_empty()).then(|| title.to_string())
        })
}

fn detect_score_for(engine: Engine, path: &Path) -> i32 {
    let files = GameFiles::title(path);
    let holds_kind = |dir: &Path, kind: &str| {
        files.items(dir).iter().any(|e| e.path().extension().is_some_and(|ext| ext.eq_ignore_ascii_case(kind)))
    };
    match engine {
        Engine::RpgMaker => {
            if rpg_maker_content_roots(path)
                .iter()
                .any(|root| has_rpg_maker_markers(&files, root))
            {
                100
            } else {
                0
            }
        }
        Engine::Tyrano => {
            if holds_kind(&path.join("data").join("scenario"), "ks")
                || files.is_dir(&path.join("tyrano"))
                || files.exists(&path.join("data").join("system").join("Config.tjs"))
            {
                return 100;
            }
            0
        }
        // Unity and Godot have dedicated modules (UnityCore, GodotCore) and are not handled here.
        Engine::Unity => 0,
        Engine::Godot => 0,
        Engine::KiriKiri => {
            if holds_kind(path, "xp3")
                || holds_kind(&path.join("data"), "xp3")
                || ["tvpwin32.exe", "krkr.exe"].iter().any(|exe| files.exists(&path.join(exe)))
            {
                return 100;
            }
            0
        }
        Engine::Other => 1, // never wins over a real match (>= 100 or renpy scores)
        Engine::RenPy => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox;
    use std::fs;

    #[test]
    fn detects_rpg_maker() {
        let core = PlaceholderCore {
            engine: Engine::RpgMaker,
            label: "RPG Maker",
        };
        let temp = tempfile::tempdir().unwrap();
        let www = temp.path().join("www").join("data");
        fs::create_dir_all(&www).unwrap();
        fs::write(www.join("System.json"), "{}").unwrap();

        assert_eq!(core.detect_score(temp.path()), 100);
        assert!(core.capabilities().saves_supported);
    }

    #[test]
    fn kirikiri_is_known_by_its_archives_or_its_own_program() {
        let core = PlaceholderCore { engine: Engine::KiriKiri, label: "KiriKiri" };
        for (file, score) in [("data.xp3", 100), ("data/voice.xp3", 100), ("krkr.exe", 100), ("tvpwin32.exe", 100), ("Title.exe", 0)] {
            let temp = tempfile::tempdir().unwrap();
            let path = temp.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
            assert_eq!(core.detect_score(temp.path()), score, "{file}");
        }
    }

    fn write_system_json(data_dir: &Path, contents: &str) {
        fs::create_dir_all(data_dir).unwrap();
        fs::write(data_dir.join("System.json"), contents).unwrap();
    }


    /// MV and MZ save in one folder, so the rest of the game can stay read-only.
    #[test]
    fn rpg_maker_mv_and_mz_only_write_their_save_folder() {
        for (script, save) in [
            ("js/rpg_core.js", "save"),
            ("js/rmmz_core.js", "save"),
            ("www/js/rpg_core.js", "www/save"),
        ] {
            let temp = tempfile::tempdir().unwrap();
            let script = temp.path().join(script);
            fs::create_dir_all(script.parent().unwrap()).unwrap();
            fs::write(script, "").unwrap();
            assert_eq!(RPG_MAKER.writable_dirs(temp.path()), [temp.path().join(save)]);
            let ctx = SaveCtx { game_id: "g", game_path: temp.path(), sandboxed: true, app_data: None };
            assert_eq!(RPG_MAKER.save_dirs(&ctx)[0], temp.path().join(save));
        }
        let app = tempfile::tempdir().unwrap();
        let app = app.path().join("Title.app");
        let content = app.join("Contents/Resources/app.nw");
        fs::create_dir_all(content.join("js")).unwrap();
        fs::write(content.join("js/rmmz_core.js"), "").unwrap();
        assert_eq!(RPG_MAKER.writable_dirs(&app), [content.join("save")]);
        // Files of an older version beside the game don't open the whole of it.
        let mixed = tempfile::tempdir().unwrap();
        for file in ["js/rmmz_core.js", "Game.ini", "RPG_RT.ini", "Game.rpgproject", "Save1.rxdata", "www/save/old.rpgsave"] {
            let file = mixed.path().join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        assert_eq!(RPG_MAKER.writable_dirs(mixed.path()), [mixed.path().join("save"), mixed.path().join("www/save")]);
        // The saves there are still found.
        let ctx = SaveCtx { game_id: "g", game_path: mixed.path(), sandboxed: true, app_data: None };
        assert!(RPG_MAKER.save_dirs(&ctx).contains(&mixed.path().to_path_buf()));
        // Older versions save next to the game.
        let old = tempfile::tempdir().unwrap();
        fs::write(old.path().join("Game.ini"), "").unwrap();
        assert_eq!(RPG_MAKER.writable_dirs(old.path()), [old.path()]);
        assert!(RPG_MAKER.is_slot_file("file1.rmmzsave"));
    }

    #[test]
    fn older_games_are_named_by_their_ini() {
        let title = |bytes: &[u8]| ini_title(bytes);
        assert_eq!(title(b"[Game]\r\nLibrary=RGSS104E.dll\r\nTitle=Paper Boat\r\n").as_deref(), Some("Paper Boat"));
        assert_eq!(title(b"[RPG_RT]\nGameTitle=Quiet Orchard\nMapEditMode=2").as_deref(), Some("Quiet Orchard"));
        assert_eq!(title("\u{feff}[Game]\nTitle=紙の舟".as_bytes()).as_deref(), Some("紙の舟"));
        let utf16: Vec<u8> = "\u{feff}[Game]\r\nTitle=紙の舟\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(title(&utf16).as_deref(), Some("紙の舟"));
        assert_eq!(title(&encoding_rs::SHIFT_JIS.encode("Title=紙の舟").0).as_deref(), Some("紙の舟"));
        // Bytes of the last one also read as a Japanese letter.
        for western in ["Café Noir", "Barque de Zoé", "Séance du soir"] {
            assert_eq!(title(&encoding_rs::WINDOWS_1252.encode(&format!("Title={western}")).0).as_deref(), Some(western));
        }
        // The game's own section has its title, wherever that is in the file.
        let sections = b"[Display]\nTitle=Main window\n[ game ]\nTitle=Paper Boat\n[Other]\nTitle=x";
        assert_eq!(title(sections).as_deref(), Some("Paper Boat"));
        assert_eq!(title(b"[Display]\nTitle=Main window\n[RPG_RT]\nGameTitle=Paper Boat").as_deref(), Some("Paper Boat"));
        assert_eq!(title(b"[Display]\nTitle=Main window\n[Game]\nTitle="), None);
        // These read as Cyrillic, Polish and Chinese, and one is in no Japanese code page.
        for other in [&encoding_rs::WINDOWS_1251.encode("Title=Корабль").0[..], &encoding_rs::WINDOWS_1250.encode("Title=Mały statek").0[..],
            &encoding_rs::GBK.encode("Title=儀式的船").0[..], b"Title=\x83\x41\x83\x42\nAuthor=\xfd\xff"] {
            assert_eq!(title(other), None, "{other:x?}");
        }
        // Another code page isn't guessed at.
        assert_eq!(title(&encoding_rs::GBK.encode("Title=纸船的故事").0), None);
        for none in ["", "[Game]\nTitle=\n", "[Game]\nLibrary=x.dll"] {
            assert_eq!(title(none.as_bytes()), None);
        }

        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("release-3");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("Game.ini"), "[Game]\nTitle=Paper Boat").unwrap();
        let found = crate::scanner::title_extract::discover_metadata_title(&game, &Engine::RpgMaker);
        assert_eq!(found.as_deref(), Some("Paper Boat"));
    }

    #[test]
    fn a_huge_file_gives_no_title() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("release-3");
        fs::create_dir_all(game.join("data")).unwrap();
        let title = || crate::scanner::title_extract::discover_metadata_title(&game, &Engine::RpgMaker);
        for (name, text) in [
            ("Game.ini", "[Game]\nTitle=Paper Boat\n"),
            ("README.txt", "Paper Boat\n"),
            ("data/System.json", r#"{"gameTitle":"Paper Boat"}"#),
        ] {
            let path = game.join(name);
            fs::write(&path, text).unwrap();
            assert_eq!(title().as_deref(), Some("Paper Boat"), "{name}");
            // Spaces, which each of them may end with.
            fs::write(&path, format!("{text}{}", " ".repeat(5 * 1024 * 1024))).unwrap();
            assert_eq!(title(), None, "{name}");
            fs::remove_file(&path).unwrap();
        }
    }

    // Desktop layout, `data/System.json` in the install root.
    #[test]
    fn rpg_maker_title_from_root_system_json() {
        let temp = tempfile::tempdir().unwrap();
        write_system_json(
            &temp.path().join("data"),
            r#"{"gameTitle":"Quillmoor","versionId":12345}"#,
        );

        assert_eq!(
            RPG_MAKER.discover_titles(temp.path()),
            vec![(100, "Quillmoor".to_string())]
        );
    }

    // Web export layout, `www/data/System.json`.
    #[test]
    fn rpg_maker_title_from_www_system_json() {
        let temp = tempfile::tempdir().unwrap();
        write_system_json(
            &temp.path().join("www").join("data"),
            r#"{"gameTitle":"Quillmoor","versionId":12345}"#,
        );

        assert_eq!(
            RPG_MAKER.discover_titles(temp.path()),
            vec![(100, "Quillmoor".to_string())]
        );
    }

    #[test]
    fn rpg_maker_title_skips_system_json_without_a_usable_title() {
        for contents in [r#"{"gameTitle":"  "}"#, r#"{"gameTitle":7}"#, "{}", "not json"] {
            let temp = tempfile::tempdir().unwrap();
            write_system_json(&temp.path().join("data"), contents);
            assert!(
                RPG_MAKER.discover_titles(temp.path()).is_empty(),
                "contents={contents}"
            );
        }
    }

    #[test]
    fn system_json_title_is_only_read_for_rpg_maker() {
        let temp = tempfile::tempdir().unwrap();
        write_system_json(&temp.path().join("data"), r#"{"gameTitle":"Quillmoor"}"#);

        let other = PlaceholderCore {
            engine: Engine::Other,
            label: "Other",
        };
        assert!(other.discover_titles(temp.path()).is_empty());
    }

    #[test]
    fn detects_tyrano() {
        let core = PlaceholderCore {
            engine: Engine::Tyrano,
            label: "Tyrano",
        };
        let temp = tempfile::tempdir().unwrap();
        let scenario = temp.path().join("data").join("scenario");
        fs::create_dir_all(&scenario).unwrap();
        fs::write(scenario.join("first.ks"), "*start\n@jump").unwrap();

        assert_eq!(core.detect_score(temp.path()), 100);
        assert!(!core.capabilities().saves_supported);
    }

    #[test]
    fn detects_kirikiri() {
        let core = PlaceholderCore {
            engine: Engine::KiriKiri,
            label: "KiriKiri",
        };
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join("data.xp3"), b"XP3").unwrap();

        assert_eq!(core.detect_score(temp.path()), 100);
    }

    #[test]
    fn other_fallback_score() {
        let core = PlaceholderCore {
            engine: Engine::Other,
            label: "Other",
        };
        let temp = tempfile::tempdir().unwrap();
        assert_eq!(core.detect_score(temp.path()), 1);
    }

    #[test]
    fn test_placeholder_cores_sandboxed_behavior() {
        let temp = tempfile::tempdir().unwrap();
        let app_data = temp.path().join("app_data");
        let game_dir = temp.path().join("RpgGame");
        let save_dir = game_dir.join("save");
        fs::create_dir_all(&save_dir).unwrap();
        fs::write(save_dir.join("file1.rpgsave"), b"save").unwrap();

        let game_id = "rpg_sb_test";
        let root = sandbox::ensure_sandbox_dirs(&app_data, game_id).unwrap();

        let rpg_core = PlaceholderCore {
            engine: Engine::RpgMaker,
            label: "RPG Maker",
        };
        assert!(rpg_core.prepare_sandbox(&root).is_ok());

        let ctx = SaveCtx {
            game_id,
            game_path: &game_dir,
            sandboxed: true,
            app_data: Some(&app_data),
        };
        let dirs = rpg_core.save_dirs(&ctx);
        assert_eq!(dirs[0], save_dir);
        let slots = rpg_core.list_slots(&ctx);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].slot_name, "file1.rpgsave");

        // Kirikiri / Tyrano / Other
        for (eng, label) in [
            (Engine::KiriKiri, "KiriKiri"),
            (Engine::Tyrano, "Tyrano"),
            (Engine::Other, "Other"),
        ] {
            let core = PlaceholderCore { engine: eng, label };
            assert!(core.prepare_sandbox(&root).is_ok());
            // Where the first two save, though the title has no saves yet.
            let known = [(Engine::KiriKiri, game_dir.join("savedata")), (Engine::Tyrano, game_dir.clone())];
            let known: Vec<_> = known.into_iter().filter(|(eng, _)| *eng == core.engine).map(|(_, dir)| dir).collect();
            assert_eq!(core.save_dirs(&ctx), known);
            assert!(core.list_slots(&ctx).is_empty());
        }
    }
}
