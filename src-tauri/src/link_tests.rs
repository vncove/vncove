//! A game's folder and its sandbox may hold links that a game or its archive put there. VNCove
//! has the reader's full rights, so nothing it does with those folders may follow one. Each test
//! gives a title such a link to `outside`, does something, and checks that `outside` was neither
//! read nor changed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::cores::{self, ArtCtx, FontCtx, MusicCtx, SaveCtx, TranslateCtx};
use crate::db::Game;
use crate::{sandbox, saves};

#[path = "../tests/support/link.rs"]
pub mod link;
use link::link_dir;

struct Lab {
    dir: tempfile::TempDir,
    ad: PathBuf,
    title: PathBuf,
    outside: PathBuf,
}

const OUTSIDE: &[(&str, &str)] = &[
    ("00_shelf_tweaks.rpy", "mine"),
    ("00_shelf_tweaks.rpyc", "mine"),
    ("00shelf_fonts.rpy", "mine"),
    ("00shelf_fonts.rpyc", "mine"),
    ("00shelf_translate.rpy", "mine"),
    ("00shelf_translate.rpyc", "mine"),
    ("1-1-LT1.save", "another title's"),
    ("persistent", "another title's"),
    ("options.rpy", "define config.save_directory = \"Private\"\ndefine config.name = \"Private\"\ndefine config.version = \"9.9\"\n"),
    ("script.rpy", "define s = Character(\"Private\")\nlabel start:\n    s \"A private line.\"\n"),
    ("game/script.rpy", "define s = Character(\"Private\")\nlabel start:\n    s \"A private line.\"\n"),
    ("game/saves/1-1-LT1.save", "another title's"),
    ("tl/shelf/en.json", "{\"private\":\"line\"}"),
];

impl Lab {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().canonicalize().unwrap();
        let lab = Self { ad: at.join("data"), title: at.join("library/Title"), outside: at.join("outside"), dir };
        fs::create_dir_all(&lab.title).unwrap();
        for (file, text) in OUTSIDE {
            lab.put(&lab.outside.join(file), text.as_bytes());
        }
        // Large enough for the art and music shelves to want them.
        lab.put(&lab.outside.join("images/private.png"), &[7; 9_000]);
        lab.put(&lab.outside.join("audio/bgm/private.ogg"), &[7; 20_000]);
        lab
    }

    fn put(&self, file: &Path, bytes: &[u8]) {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    }

    fn link(&self, at: &Path) {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        link_dir(&self.outside, at).unwrap();
    }

    fn game(&self, engine: &str, sandboxed: bool) -> Game {
        serde_json::from_value(serde_json::json!({
            "id": "title", "title": "Title", "path": self.title, "engine": engine, "sandboxed": sandboxed,
            "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
        }))
        .unwrap()
    }

    /// Every file outside the title, with its contents and rights.
    fn snapshot(&self) -> BTreeMap<PathBuf, (Vec<u8>, bool, u32)> {
        walkdir::WalkDir::new(&self.outside)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| {
                let meta = fs::metadata(e.path()).unwrap();
                #[cfg(unix)]
                let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
                #[cfg(not(unix))]
                let mode = 0;
                (e.path().to_owned(), (fs::read(e.path()).unwrap(), meta.permissions().readonly(), mode))
            })
            .collect()
    }

    /// Nothing VNCove keeps, or put in the title, holds anything from outside.
    fn assert_nothing_copied(&self, what: &str) {
        let private = [&[7u8; 9_000][..], &[7u8; 20_000][..], b"another title's"];
        for place in [&self.ad, &self.title] {
            for entry in walkdir::WalkDir::new(place).into_iter().flatten().filter(|e| e.file_type().is_file()) {
                let bytes = fs::read(entry.path()).unwrap();
                assert!(!private.contains(&&bytes[..]), "{what}: copied to {}", entry.path().display());
            }
        }
    }
}

/// Folders VNCove looks for scripts in. Each is made to lead outside.
const SCRIPT_FOLDERS: &[&str] = &["game", "Inner", "Title.app/Contents/Resources/autorun", "Title.app/Contents/Resources/autorun/game"];

#[test]
fn adding_and_removing_scripts_changes_nothing_through_a_link() {
    let tweaks = |on: bool| Some(serde_json::json!({ "skip_unseen": on }).to_string());
    for folder in SCRIPT_FOLDERS {
        let lab = Lab::new();
        lab.link(&lab.title.join(folder));
        let before = lab.snapshot();
        let core = cores::get_by_str("renpy");
        let root = core.project_root(&lab.title).unwrap();
        let font = lab.dir.path().join("Nice.ttf");
        lab.put(&font, b"font");
        for on in [true, false] {
            cores::renpy::launch::apply_tweaks(&lab.title, tweaks(on).as_deref());
        }
        let fonts = FontCtx { game_path: &lab.title, project_root: &root, font_paths: &[font], app_data: &lab.ad };
        let _ = core.apply_fonts(&fonts);
        let _ = core.disable_fonts(&fonts);
        let units = [("Hello".to_string(), "Hallo".to_string())];
        let lines = TranslateCtx {
            game_path: &lab.title, project_root: &root, target_lang: "de", app_data: &lab.ad, translated_units: &units,
        };
        let _ = core.apply_translation(&lines);
        let _ = core.disable_translation(&lines);
        assert!(core.extract_text_units(&lines).unwrap_or_default().is_empty(), "{folder}");
        assert_eq!(lab.snapshot(), before, "{folder}");
    }
}

#[test]
fn a_translation_folder_that_is_a_link_is_left_alone() {
    for folder in ["game/tl", "game/tl/shelf"] {
        let lab = Lab::new();
        lab.link(&lab.title.join(folder));
        lab.put(&lab.title.join("game/script.rpy"), b"label start:\n");
        let before = lab.snapshot();
        let units = [("Hello".to_string(), "Hallo".to_string())];
        let lines = TranslateCtx {
            game_path: &lab.title, project_root: &lab.title, target_lang: "de", app_data: &lab.ad, translated_units: &units,
        };
        assert!(cores::get_by_str("renpy").apply_translation(&lines).is_err(), "{folder}");
        assert_eq!(lab.snapshot(), before, "{folder}");
    }
}

#[test]
fn nothing_is_learned_about_a_title_through_a_link() {
    for folder in SCRIPT_FOLDERS {
        let lab = Lab::new();
        lab.link(&lab.title.join(folder));
        let core = cores::get_by_str("renpy");
        assert_eq!(core.discover_titles(&lab.title), [], "{folder}");
        assert_eq!(core.discover_version(&lab.title), None, "{folder}");
        assert_eq!(cores::renpy::discover_save_directory(&lab.title), None, "{folder}");
        assert!(core.estimate_script_length(&lab.title).unwrap().is_none(), "{folder}");
        assert_eq!(core.detect_score(&lab.title), 0, "{folder}");
    }
}

#[test]
fn art_and_music_are_not_copied_through_a_link() {
    for folder in SCRIPT_FOLDERS.iter().chain(&["game/images", "game/audio"]) {
        let lab = Lab::new();
        lab.link(&lab.title.join(folder));
        let core = cores::get_by_str("renpy");
        let art = core.extract_art(&ArtCtx { game_path: &lab.title, app_data: &lab.ad, game_id: "title", max_files: 0 });
        let music = core.extract_music(&MusicCtx {
            game_path: &lab.title, app_data: &lab.ad, game_id: "title", max_files: 0, include_voice: true,
        });
        assert!(art.is_err() && music.is_err(), "{folder}");
        lab.assert_nothing_copied(folder);
    }
}

#[test]
#[cfg(unix)]
fn art_and_music_are_not_copied_from_linked_files() {
    let lab = Lab::new();
    fs::create_dir_all(lab.title.join("game")).unwrap();
    for (from, name) in [("images/private.png", "hero.png"), ("audio/bgm/private.ogg", "bgm_theme.ogg")] {
        std::os::unix::fs::symlink(lab.outside.join(from), lab.title.join("game").join(name)).unwrap();
    }
    let core = cores::get_by_str("renpy");
    let _ = core.extract_art(&ArtCtx { game_path: &lab.title, app_data: &lab.ad, game_id: "title", max_files: 0 });
    let _ = core.extract_music(&MusicCtx {
        game_path: &lab.title, app_data: &lab.ad, game_id: "title", max_files: 0, include_voice: true,
    });
    lab.assert_nothing_copied("linked files");
}

#[test]
#[cfg(unix)]
fn preparing_a_title_for_launch_changes_nothing_through_a_link() {
    for link in ["Title.app/Contents/MacOS", "Title.app/Contents", "Title.app", "Inner"] {
        let lab = Lab::new();
        lab.put(&lab.outside.join("Contents/MacOS/tool"), b"#!/bin/sh\n");
        lab.put(&lab.outside.join("MacOS/tool"), b"#!/bin/sh\n");
        lab.put(&lab.outside.join("Deep.app/Contents/MacOS/tool"), b"#!/bin/sh\n");
        lab.link(&lab.title.join(link));
        let before = lab.snapshot();
        crate::cores::host::repair_launch_permissions(&lab.title);
        assert_eq!(lab.snapshot(), before, "{link}");
    }
}

#[test]
#[cfg(target_os = "macos")]
fn download_flags_are_not_changed_through_a_link() {
    use crate::cores::host::{carry_quarantine, clear_quarantine, mark_downloaded, quarantine_flag};
    let lab = Lab::new();
    let (marked, unmarked) = (lab.outside.join("script.rpy"), lab.outside.join("options.rpy"));
    mark_downloaded(&marked);
    let own = lab.title.join("own.txt");
    lab.put(&own, b"own");
    lab.link(&lab.title.join("folder"));
    for file in [&marked, &unmarked] {
        std::os::unix::fs::symlink(file, lab.title.join(file.file_name().unwrap())).unwrap();
    }
    let zip = lab.dir.path().join("title.zip");
    lab.put(&zip, b"zip");
    mark_downloaded(&zip);

    carry_quarantine(&zip, &lab.title);
    assert!(quarantine_flag(&own).is_some());
    assert_eq!(quarantine_flag(&unmarked), None);
    clear_quarantine(&lab.title);
    assert_eq!(quarantine_flag(&own), None);
    assert!(quarantine_flag(&marked).is_some());
}

/// The folders this engine saves in, for a sandboxed title.
fn own_save_dirs(lab: &Lab, game: &Game) -> Vec<PathBuf> {
    let ctx = SaveCtx { game_id: &game.id, game_path: &lab.title, sandboxed: true, app_data: Some(&lab.ad) };
    cores::get_by_str(&game.engine).save_dirs(&ctx)
}

#[test]
fn saves_are_not_listed_copied_or_deleted_through_a_link() {
    for engine in ["renpy", "godot", "unity", "rpgmaker"] {
        let count = own_save_dirs(&Lab::new(), &Lab::new().game(engine, true)).len();
        for index in 0..count {
            let lab = Lab::new();
            let game = lab.game(engine, true);
            let dir = own_save_dirs(&lab, &game)[index].clone();
            // The folder itself, and one above it.
            for link in [dir.clone(), dir.parent().unwrap().to_owned()] {
                if link == lab.title {
                    continue;
                }
                let what = format!("{engine}: {}", link.display());
                let _ = fs::remove_dir_all(&lab.ad);
                let _ = fs::remove_dir_all(&lab.title);
                lab.put(&lab.outside.join(dir.file_name().unwrap()).join("1-1-LT1.save"), b"another title's");
                lab.link(&link);
                let before = lab.snapshot();
                let ctx = SaveCtx { game_id: "title", game_path: &lab.title, sandboxed: true, app_data: Some(&lab.ad) };
                assert!(cores::get_by_str(engine).list_slots(&ctx).is_empty(), "{what}");
                let _ = saves::purge_live_saves(&game, &lab.ad, &[]);
                assert_eq!(lab.snapshot(), before, "{what}");
                let other = Game { id: "other".into(), path: lab.dir.path().join("Other").to_string_lossy().into(), ..game.clone() };
                let _ = saves::copy_saves_between_games(&lab.ad, &game, &other);
                let _ = saves::copy_saves_between_games(&lab.ad, &other, &game);
                let _ = saves::migrate_sandbox_toggle(&lab.ad, &game, true);
                let _ = saves::export_game_progress(
                    &lab.ad, "title", "Title", engine, true, &saves::places(&game, &lab.ad), &lab.ad.join("out.zip"),
                );
                assert!(!lab.ad.join("out.zip").exists(), "{what}: exported");
                assert_eq!(lab.snapshot(), before, "{what}");
                lab.assert_nothing_copied(&what);
            }
        }
    }
}

#[test]
#[cfg(unix)]
fn a_save_that_is_a_link_is_not_a_save() {
    let lab = Lab::new();
    let game = lab.game("renpy", true);
    let dir = own_save_dirs(&lab, &game)[0].clone();
    fs::create_dir_all(&dir).unwrap();
    std::os::unix::fs::symlink(lab.outside.join("1-1-LT1.save"), dir.join("1-1-LT1.save")).unwrap();
    let ctx = SaveCtx { game_id: "title", game_path: &lab.title, sandboxed: true, app_data: Some(&lab.ad) };
    assert!(cores::get_by_str("renpy").list_slots(&ctx).is_empty());
}

#[test]
fn a_sandbox_is_measured_without_leaving_it() {
    let lab = Lab::new();
    let root = sandbox::ensure_sandbox_dirs(&lab.ad, "title").unwrap();
    lab.put(&root.join("home/own.bin"), &[0; 100]);
    lab.link(&root.join("home/away"));
    link_dir(&root, &root.join("home/round")).unwrap();
    assert_eq!(sandbox::sandbox_size_bytes(&lab.ad, "title"), 100);
}

/// The game names its own save folder, so it could name another title's.
#[test]
fn a_sandboxed_title_has_no_saves_outside_its_own_folders() {
    for engine in ["renpy", "godot", "unity", "rpgmaker", "kirikiri", "tyrano", "other"] {
        let lab = Lab::new();
        lab.put(&lab.title.join("game/options.rpy"), b"define config.save_directory = \"Another\"\n");
        lab.put(&lab.title.join("project.godot"), b"config/name=\"Another\"\n");
        lab.put(&lab.title.join("Title_Data/app.info"), b"Another\nAnother\n");
        let sandbox = sandbox::sandbox_root(&lab.ad, "title");
        for dir in own_save_dirs(&lab, &lab.game(engine, true)) {
            assert!(dir.starts_with(&sandbox) || dir.starts_with(&lab.title), "{engine}: {}", dir.display());
        }
    }
}
