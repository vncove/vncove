//! Engine identity + thin launch facade over `cores`.

use serde::{Serialize, Deserialize};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::collections::HashMap;

use crate::containment::Containment;
use crate::cores::{self, FeatureOpts, LaunchCtx};
use crate::cores::host::SpawnedProcess;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Engine {
    #[serde(rename = "renpy")]
    RenPy,
    #[serde(rename = "rpgmaker")]
    RpgMaker,
    #[serde(rename = "unity")]
    Unity,
    #[serde(rename = "kirikiri")]
    KiriKiri,
    #[serde(rename = "tyrano")]
    Tyrano,
    #[serde(rename = "godot")]
    Godot,
    #[serde(rename = "other")]
    Other,
}

impl Engine {
    pub fn as_str(&self) -> &'static str {
        match self {
            Engine::RenPy => "renpy",
            Engine::RpgMaker => "rpgmaker",
            Engine::Unity => "unity",
            Engine::KiriKiri => "kirikiri",
            Engine::Tyrano => "tyrano",
            Engine::Godot => "godot",
            Engine::Other => "other",
        }
    }

    pub fn label(&self) -> &'static str {
        cores::get(self.clone()).label()
    }
}

impl FromStr for Engine {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(match s.to_lowercase().as_str() {
            "renpy" | "ren_py" | "ren'py" => Engine::RenPy,
            "rpgmaker" | "rpg_maker" => Engine::RpgMaker,
            "unity" => Engine::Unity,
            "kirikiri" | "kiri_kiri" => Engine::KiriKiri,
            "tyrano" => Engine::Tyrano,
            "godot" => Engine::Godot,
            "other" => Engine::Other,
            _ => Engine::Other,
        })
    }
}

impl std::fmt::Display for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.as_str())
    }
}

/// Options influencing launch beyond basic env sandboxing.
#[derive(Default, Clone)]
pub struct LaunchOptions {
    /// Pinned host runtime / SDK path.
    pub pinned_runtime: Option<PathBuf>,
    pub a11y_tts: bool,
    pub a11y_fonts: bool,
    pub a11y_translate: bool,
    pub override_annoyances: bool,
    pub wine_prefix: Option<PathBuf>,
    /// Optional save slot for resume (e.g. Ren'Py `RENPY_AUTO_LOAD`).
    pub load_slot: Option<String>,
    /// Auto-matched host runtime path (Spark-style rehost, used before Wine).
    pub auto_matched_sdk: Option<PathBuf>,
    pub tweaks: Option<String>,
}

pub fn launch_game_with_opts(
    game_path: &Path,
    engine: &Engine,
    env: Option<&HashMap<String, String>>,
    containment: &Containment,
    opts: LaunchOptions,
) -> Result<SpawnedProcess, String> {
    if !crate::game_files::chosen::exists(game_path) {
        return Err("This title’s folder is missing.".into());
    }

    crate::cores::host::repair_launch_permissions(game_path);
    #[cfg(target_os = "macos")]
    crate::cores::host::clear_quarantine(game_path);

    let core = cores::get(engine.clone());

    let mut merged = env.cloned().unwrap_or_default();
    // Global a11y markers
    if opts.a11y_fonts {
        merged.insert("VNCOVE_A11Y_FONTS".into(), "1".into());
    }
    if opts.a11y_translate {
        merged.insert("VNCOVE_A11Y_TRANSLATE".into(), "1".into());
        if std::env::var_os("LANG").is_none() {
            merged.insert("LANG".into(), "en_US.UTF-8".into());
        }
    }
    let feature = FeatureOpts::from(&opts);
    for (k, v) in core.launch_env_extras(&feature) {
        merged.insert(k, v);
    }
    if let Some(ref slot) = opts.load_slot {
        for (k, v) in core.slot_launch_env(slot) {
            merged.insert(k, v);
        }
    }

    let env_owned = if merged.is_empty() { None } else { Some(merged) };
    let ctx = LaunchCtx {
        game_path,
        env: env_owned.as_ref(),
        containment,
        opts: feature,
    };
    core.launch(&ctx)
}
