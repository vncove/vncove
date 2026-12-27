//! Write / disable Ren'Py translations on disk.
//!
//! **apply**: writes a JSON translation map to `game/tl/shelf/<lang>.json`
//! and injects `game/00shelf_translate.rpy` which hooks `config.say_menu_text_filter`
//! to apply the translations at runtime.
//!
//! **disable**: removes the injected script (translations stop loading).
//! **re_enable**: re-writes inject for an existing pack without redoing units.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::cores::{TranslateSnapshot, TranslationLayerStatus};
use crate::game_files::GameFiles;

const INJECT_NAME: &str = "00shelf_translate.rpy";
const STATE_NAME: &str = ".shelf_translate_state.json";

#[derive(Debug, serde::Serialize, serde::Deserialize, Default)]
struct TranslateState {
    lang: String,
    units_written: u32,
}

/// The title's own files, and its `game/` folder.
fn open_title(game_path: &Path) -> Result<(GameFiles, PathBuf), String> {
    let files = GameFiles::title(game_path);
    let game_dir = crate::cores::renpy::project::find_project_root(game_path)?.join("game");
    if !files.is_dir(&game_dir) {
        return Err(format!("game/ directory not found under {}", game_path.display()));
    }
    Ok((files, game_dir))
}

fn tl_shelf_dir(game_dir: &Path) -> PathBuf {
    game_dir.join("tl").join("shelf")
}

fn write_state(files: &GameFiles, game_dir: &Path, state: &TranslateState) -> Result<(), String> {
    let path = game_dir.join(STATE_NAME);
    let json = serde_json::to_string_pretty(state).map_err(|e| e.to_string())?;
    files.write(&path, json.as_bytes()).map_err(|e| e.to_string())
}

fn read_state(files: &GameFiles, game_dir: &Path) -> Option<TranslateState> {
    let path = game_dir.join(STATE_NAME);
    let raw = files.read_to_string(&path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// `lang` names a file and is written into a script, so allow only language-tag characters.
fn is_valid_lang(lang: &str) -> bool {
    (1..=32).contains(&lang.len())
        && lang.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

/// Load existing source→translation map for a language (empty if missing).
pub fn load_map(game_path: &Path, lang: &str) -> HashMap<String, String> {
    let Some((files, game_dir)) = open_title(game_path).ok().filter(|_| is_valid_lang(lang)) else {
        return HashMap::new();
    };
    let path = tl_shelf_dir(&game_dir).join(format!("{lang}.json"));
    let Ok(raw) = files.read_to_string(&path) else {
        return HashMap::new();
    };
    let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) else {
        return HashMap::new();
    };
    map
}

/// Status of the translation layer for Reading tools UI.
pub fn status(game_path: &Path) -> TranslationLayerStatus {
    let Ok((files, game_dir)) = open_title(game_path) else {
        return TranslationLayerStatus::inactive();
    };
    let active = files.exists(&game_dir.join(INJECT_NAME));
    let state = read_state(&files, &game_dir);
    let packs: Vec<PathBuf> = files
        .items(&tl_shelf_dir(&game_dir))
        .iter()
        .map(|item| item.path())
        .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("json"))
        .collect();
    let lang = state
        .as_ref()
        .map(|s| s.lang.clone())
        .filter(|l| is_valid_lang(l))
        // Infer from first JSON pack if state missing
        .or_else(|| packs.first()?.file_stem().map(|s| s.to_string_lossy().into_owned()));
    let lines_mapped = lang
        .as_ref()
        .map(|l| load_map(game_path, l).len() as u32)
        .or_else(|| state.map(|s| s.units_written))
        .unwrap_or(0);
    let has_pack = lines_mapped > 0 || !packs.is_empty();

    TranslationLayerStatus {
        active,
        lang,
        lines_mapped,
        has_pack,
    }
}

/// Write the translation JSON and bootstrap script.
pub fn apply(
    game_path: &Path,
    lang: &str,
    translated_units: &[(String, String)], // (original_text, translated_text)
) -> Result<TranslateSnapshot, String> {
    let (files, game_dir) = open_title(game_path)?;
    let lang = lang.trim();
    if lang.is_empty() {
        return Err("Language code is required (e.g. en).".into());
    }
    if !is_valid_lang(lang) {
        return Err("Use a language code like en, ja or zh-Hans.".into());
    }

    // Create tl/shelf/ directory
    let tl_dir = tl_shelf_dir(&game_dir);
    if files.check(&tl_dir).is_err() {
        return Err("This game’s translation folder is a link to somewhere else, so nothing was written.".into());
    }
    files.create_dir_all(&tl_dir).map_err(|e| format!("Failed to create tl/shelf/: {e}"))?;

    // Build translation map: source text → translated text
    let mut map = serde_json::Map::new();
    for (source, translated) in translated_units {
        if !source.is_empty() && !translated.is_empty() {
            map.insert(source.clone(), serde_json::Value::String(translated.clone()));
        }
    }
    let units_written = map.len() as u32;
    if units_written == 0 {
        return Err("No translated lines to apply.".into());
    }

    // Write the JSON translation file
    let json_path = tl_dir.join(format!("{lang}.json"));
    let json_content =
        serde_json::to_string_pretty(&map).map_err(|e| format!("JSON serialize: {e}"))?;
    files
        .write(&json_path, json_content.as_bytes())
        .map_err(|e| format!("Failed to write {}: {e}", json_path.display()))?;

    write_inject(&files, &game_dir, lang)?;
    write_state(
        &files,
        &game_dir,
        &TranslateState {
            lang: lang.to_string(),
            units_written,
        },
    )?;

    Ok(TranslateSnapshot {
        lang: lang.to_string(),
        units_written,
        tl_dir: tl_dir.to_string_lossy().into_owned(),
    })
}

/// Re-enable last pack (or given lang) without re-submitting units.
pub fn re_enable(game_path: &Path, lang: Option<&str>) -> Result<TranslateSnapshot, String> {
    let (files, game_dir) = open_title(game_path)?;
    let status = status(game_path);
    let lang = lang
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or(status.lang)
        .ok_or_else(|| "No translation pack found. Apply translations first.".to_string())?;

    if !is_valid_lang(&lang) {
        return Err("Use a language code like en, ja or zh-Hans.".into());
    }
    let map = load_map(game_path, &lang);
    if map.is_empty() {
        return Err(format!(
            "No saved pack for language “{lang}”. Translate lines, then apply."
        ));
    }

    write_inject(&files, &game_dir, &lang)?;
    let units_written = map.len() as u32;
    write_state(
        &files,
        &game_dir,
        &TranslateState {
            lang: lang.clone(),
            units_written,
        },
    )?;

    Ok(TranslateSnapshot {
        lang,
        units_written,
        tl_dir: tl_shelf_dir(&game_dir).to_string_lossy().into_owned(),
    })
}

fn write_inject(files: &GameFiles, game_dir: &Path, lang: &str) -> Result<(), String> {
    let bootstrap = generate_bootstrap(lang);
    let rpy_path = game_dir.join(INJECT_NAME);
    files
        .write(&rpy_path, bootstrap.as_bytes())
        .map_err(|e| format!("Failed to write {INJECT_NAME}: {e}"))?;
    let rpyc = game_dir.join(format!("{INJECT_NAME}c"));
    let _ = files.remove_file(&rpyc);
    Ok(())
}

/// Remove the injected translation script (but keep the JSON for re-enable).
pub fn disable(game_path: &Path) -> Result<(), String> {
    let (files, game_dir) = open_title(game_path)?;
    let rpy_path = game_dir.join(INJECT_NAME);
    files.remove_file(&rpy_path).map_err(|e| format!("Failed to remove {INJECT_NAME}: {e}"))?;
    let rpyc = game_dir.join(format!("{INJECT_NAME}c"));
    let _ = files.remove_file(&rpyc);
    Ok(())
}

/// Check whether translations are currently injected.
pub fn is_active(game_path: &Path) -> bool {
    open_title(game_path).is_ok_and(|(files, game_dir)| files.exists(&game_dir.join(INJECT_NAME)))
}

/// Generate the Ren'Py init script that hooks `config.say_menu_text_filter`.
fn generate_bootstrap(lang: &str) -> String {
    format!(
        r#"# VNCove — translation injection (auto-generated, safe to delete)
# Re-enable by running VNCove; disable by deleting this file.
init 999 python:
    import json, os

    _shelf_tl = {{}}
    _shelf_tl_path = os.path.join(config.gamedir, "tl", "shelf", "{lang}.json")
    if os.path.exists(_shelf_tl_path):
        try:
            with open(_shelf_tl_path, "r", encoding="utf-8") as _f:
                _shelf_tl = json.load(_f)
        except Exception:
            pass

    if _shelf_tl:
        _shelf_prev_filter = getattr(config, "say_menu_text_filter", None)

        def _shelf_text_filter(s):
            translated = _shelf_tl.get(s, s)
            if _shelf_prev_filter is not None and translated == s:
                return _shelf_prev_filter(s)
            return translated

        config.say_menu_text_filter = _shelf_text_filter
"#
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    #[cfg(unix)]
    fn translations_are_not_written_through_links() {
        use std::os::unix::fs::symlink;
        let temp = tempfile::tempdir().unwrap();
        let (game, outside) = (temp.path().join("Title/game"), temp.path().join("outside"));
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(&outside).unwrap();
        let private = outside.join("diary.txt");
        fs::write(&private, "mine").unwrap();
        let units = vec![("Hello".to_string(), "Hola".to_string())];

        symlink(&outside, game.join("tl")).unwrap();
        assert!(apply(game.parent().unwrap(), "es", &units).is_err());
        assert_eq!(fs::read_dir(&outside).unwrap().count(), 1);

        fs::remove_file(game.join("tl")).unwrap();
        fs::create_dir_all(game.join("tl/shelf")).unwrap();
        for name in ["tl/shelf/es.json", INJECT_NAME, STATE_NAME] {
            symlink(&private, game.join(name)).unwrap();
        }
        apply(game.parent().unwrap(), "es", &units).unwrap();
        assert_eq!(fs::read_to_string(&private).unwrap(), "mine");
    }

    #[test]
    fn test_apply_and_status_and_disable() {
        let temp = tempfile::tempdir().unwrap();
        let proj = temp.path();
        let game = proj.join("game");
        fs::create_dir_all(&game).unwrap();

        let units = vec![("Hello".to_string(), "Hola".to_string())];

        let snapshot = apply(proj, "es", &units).unwrap();
        assert_eq!(snapshot.lang, "es");
        assert_eq!(snapshot.units_written, 1);
        assert!(is_active(proj));

        let stat = status(proj);
        assert!(stat.active);
        assert_eq!(stat.lang.as_deref(), Some("es"));
        assert_eq!(stat.lines_mapped, 1);

        let map = load_map(proj, "es");
        assert_eq!(map.get("Hello").map(String::as_str), Some("Hola"));

        disable(proj).unwrap();
        assert!(!is_active(proj));
        let stat_after = status(proj);
        assert!(!stat_after.active);
        assert!(stat_after.has_pack);

        // Re-enable
        let re = re_enable(proj, Some("es")).unwrap();
        assert_eq!(re.lang, "es");
        assert!(is_active(proj));
    }

    #[test]
    fn language_codes_cannot_leave_the_pack_folder_or_add_script() {
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("game")).unwrap();
        let units = vec![("Hello".to_string(), "Hola".to_string())];
        for lang in ["../../evil", "en\")\n    os.system(\"id\")#", "a/b", "a\\b"] {
            assert!(apply(temp.path(), lang, &units).is_err(), "{lang}");
            assert!(re_enable(temp.path(), Some(lang)).unwrap_err().contains("language code"), "{lang}");
        }
        assert!(!is_active(temp.path()));
        assert!(apply(temp.path(), "zh-Hans", &units).is_ok());
    }
}
