//! Core registration and discovery.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::godot::GodotCore;
use super::placeholder::PlaceholderCore;
use super::renpy::RenPyCore;
use super::unity::UnityCore;
use super::{CoreCapabilities, EngineCore};
use crate::engine::Engine;

/// Public catalog entry for the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreInfo {
    pub id: String,
    pub label: String,
    pub capabilities: CoreCapabilities,
}

static RENPY: RenPyCore = RenPyCore;
static GODOT: GodotCore = GodotCore;
static UNITY: UnityCore = UnityCore;
static PLACEHOLDER_RPG: PlaceholderCore = PlaceholderCore {
    engine: Engine::RpgMaker,
    label: "RPG Maker",
};
static PLACEHOLDER_KIRIKIRI: PlaceholderCore = PlaceholderCore {
    engine: Engine::KiriKiri,
    label: "KiriKiri",
};
static PLACEHOLDER_TYRANO: PlaceholderCore = PlaceholderCore {
    engine: Engine::Tyrano,
    label: "Tyrano",
};
static PLACEHOLDER_OTHER: PlaceholderCore = PlaceholderCore {
    engine: Engine::Other,
    label: "Other",
};

fn all_cores() -> [&'static dyn EngineCore; 7] {
    [
        &RENPY,
        &GODOT,
        &UNITY,
        &PLACEHOLDER_RPG,
        &PLACEHOLDER_KIRIKIRI,
        &PLACEHOLDER_TYRANO,
        &PLACEHOLDER_OTHER,
    ]
}

pub fn get(id: Engine) -> &'static dyn EngineCore {
    match id {
        Engine::RenPy => &RENPY,
        Engine::Godot => &GODOT,
        Engine::Unity => &UNITY,
        Engine::RpgMaker => &PLACEHOLDER_RPG,
        Engine::KiriKiri => &PLACEHOLDER_KIRIKIRI,
        Engine::Tyrano => &PLACEHOLDER_TYRANO,
        Engine::Other => &PLACEHOLDER_OTHER,
    }
}

pub fn get_by_str(s: &str) -> &'static dyn EngineCore {
    get(s.parse().unwrap_or(Engine::Other))
}

/// Highest detect_score wins; ties prefer earlier cores (Ren'Py first).
pub fn detect(path: &Path) -> Engine {
    let mut best = Engine::Other;
    let mut best_score = 0i32;
    for core in all_cores() {
        let score = core.detect_score(path);
        if score > best_score {
            best_score = score;
            best = core.id();
        }
    }
    best
}

/// Peek a zip archive (entry names only) for engine markers — import preview.
#[allow(clippy::disallowed_methods, reason = "a ZIP the reader chose")]
pub fn detect_zip(zip_path: &Path) -> Engine {
    use std::fs::File;
    use zip::ZipArchive;

    let Ok(file) = File::open(zip_path) else {
        return Engine::Other;
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return Engine::Other;
    };

    let mut best = Engine::Other;
    let mut best_score = 0i32;
    let limit = archive.len().min(8_000);
    for i in 0..limit {
        let Ok(entry) = archive.by_index(i) else {
            continue;
        };
        let Ok(name) = entry.name() else {
            continue;
        };
        let name = name.as_ref();
        // Ren'Py is the only full core; placeholders get light path hints.
        let renpy = super::renpy::score_zip_entry(name);
        if renpy > best_score {
            best_score = renpy;
            best = Engine::RenPy;
            if best_score >= 200 {
                return best;
            }
        }
        let score = placeholder_zip_score(name);
        if score > best_score {
            best_score = score;
            best = score_engine_for_zip_hint(name);
        }
    }
    best
}

fn placeholder_zip_score(name: &str) -> i32 {
    let n = name.replace('\\', "/").to_ascii_lowercase();
    if n.contains("www/js/rpg_")
        || n.contains("/js/rpg_core")
        || n.ends_with("game.rpgproject")
        || n.contains("data/system.json") && n.contains("js/")
    {
        return 120;
    }
    if n.ends_with("project.godot") || n.ends_with(".pck") {
        return 120;
    }
    if n.ends_with("data.xp3") || n.ends_with(".xp3") {
        return 110;
    }
    if n.contains("unityplayer") || n.ends_with("globalgamemanagers") {
        return 110;
    }
    if n.contains("tyranoscript") || n.contains("tyrano/") {
        return 110;
    }
    0
}

fn score_engine_for_zip_hint(name: &str) -> Engine {
    let n = name.replace('\\', "/").to_ascii_lowercase();
    if n.contains("rpg_") || n.ends_with("game.rpgproject") || n.contains("data/system.json") {
        Engine::RpgMaker
    } else if n.ends_with("project.godot") || n.ends_with(".pck") {
        Engine::Godot
    } else if n.ends_with(".xp3") || n.contains("data.xp3") {
        Engine::KiriKiri
    } else if n.contains("unityplayer") || n.contains("globalgamemanagers") {
        Engine::Unity
    } else if n.contains("tyrano") {
        Engine::Tyrano
    } else {
        Engine::Other
    }
}

pub fn catalog() -> Vec<CoreInfo> {
    all_cores()
        .iter()
        .map(|c| CoreInfo {
            id: c.id().as_str().to_string(),
            label: c.label().to_string(),
            capabilities: c.capabilities(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_catalog_contains_all_supported_engines() {
        let cat = catalog();
        assert_eq!(cat.len(), 7);
        let ids: Vec<&str> = cat.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "renpy",
                "godot",
                "unity",
                "rpgmaker",
                "kirikiri",
                "tyrano",
                "other"
            ]
        );

        let renpy = cat.iter().find(|c| c.id == "renpy").unwrap();
        assert_eq!(renpy.label, "Ren'Py");
        assert!(renpy.capabilities.saves_supported);
        assert!(renpy.capabilities.host_runtime_match);

        let godot = cat.iter().find(|c| c.id == "godot").unwrap();
        assert_eq!(godot.label, "Godot");
        assert!(godot.capabilities.saves_supported);
        assert!(!godot.capabilities.host_runtime_match);

        let unity = cat.iter().find(|c| c.id == "unity").unwrap();
        assert_eq!(unity.label, "Unity");
        assert!(unity.capabilities.saves_supported);
    }

    #[test]
    fn test_get_and_get_by_str() {
        assert_eq!(get(Engine::RenPy).id(), Engine::RenPy);
        assert_eq!(get(Engine::Godot).id(), Engine::Godot);
        assert_eq!(get(Engine::Unity).id(), Engine::Unity);
        assert_eq!(get(Engine::RpgMaker).id(), Engine::RpgMaker);
        assert_eq!(get(Engine::KiriKiri).id(), Engine::KiriKiri);
        assert_eq!(get(Engine::Tyrano).id(), Engine::Tyrano);
        assert_eq!(get(Engine::Other).id(), Engine::Other);

        assert_eq!(get_by_str("renpy").id(), Engine::RenPy);
        assert_eq!(get_by_str("godot").id(), Engine::Godot);
        assert_eq!(get_by_str("unity").id(), Engine::Unity);
        assert_eq!(get_by_str("nonexistent").id(), Engine::Other);
    }

    #[test]
    fn test_detect_precedence() {
        let temp = tempfile::tempdir().unwrap();
        // Initially empty => Other
        assert_eq!(detect(temp.path()), Engine::Other);

        // Add Unity marker
        fs::write(temp.path().join("UnityPlayer.dll"), b"MZ").unwrap();
        assert_eq!(detect(temp.path()), Engine::Unity);
    }
}
