//! Ren'Py engine tweaks & annoyance overrides.
//!
//! Provides granular, per-feature tweaks for Ren'Py titles:
//! 1. Process environment variables (`RENPY_*`) applied at launch.
//! 2. Isolated drop-in initialization script (`game/00_shelf_tweaks.rpy`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;

use crate::game_files::GameFiles;

const SCRIPT_NAME: &str = "00_shelf_tweaks.rpy";
const SCRIPT_BYTECODE: &str = "00_shelf_tweaks.rpyc";

/// Granular per-feature tweak options for Ren'Py games.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct RenpyTweaks {
    // Startup & Display
    #[serde(default)]
    pub skip_splashscreen: bool,
    #[serde(default)]
    pub force_windowed: bool,
    #[serde(default)]
    pub crisp_retina_text: bool,

    // Flow & Skipping
    #[serde(default)]
    pub skip_unseen: bool,
    #[serde(default)]
    pub skip_after_choices: bool,
    #[serde(default)]
    pub fast_skip: bool,
    #[serde(default)]
    pub bypass_hard_pauses: bool,
    #[serde(default)]
    pub instant_text: bool,
    #[serde(default)]
    pub autosave_on_choice: bool,

    // Navigation & Safety Nets
    #[serde(default)]
    pub restore_rollback: bool,
    #[serde(default)]
    pub extended_history: bool,
    #[serde(default)]
    pub developer_tools: bool,

    // Typography & Visual Accessibility
    #[serde(default)]
    pub dyslexic_font: bool,
    #[serde(default)]
    pub larger_text: bool,
    #[serde(default)]
    pub high_contrast_text: bool,
    #[serde(default)]
    pub solid_textbox: bool,
    #[serde(default)]
    pub auto_forward_pacing: bool,

    // Hardware & Audio
    #[serde(default)]
    pub disable_joystick: bool,
    #[serde(default)]
    pub audio_buffer_fix: bool,
    #[serde(default)]
    pub offline_mode: bool,
}

impl RenpyTweaks {
    /// Check whether any script-level (python init) tweak is enabled.
    pub fn has_script_tweaks(&self) -> bool {
        self.skip_unseen
            || self.skip_after_choices
            || self.fast_skip
            || self.bypass_hard_pauses
            || self.instant_text
            || self.autosave_on_choice
            || self.restore_rollback
            || self.extended_history
            || self.developer_tools
            || self.dyslexic_font
            || self.larger_text
            || self.high_contrast_text
            || self.solid_textbox
            || self.auto_forward_pacing
    }

    /// Check whether any tweak (env or script) is enabled.
    pub fn is_any_enabled(&self) -> bool {
        self.skip_splashscreen
            || self.force_windowed
            || self.crisp_retina_text
            || self.disable_joystick
            || self.audio_buffer_fix
            || self.offline_mode
            || self.has_script_tweaks()
    }
}

/// Build process environment variables for enabled flags.
pub fn build_env_vars(tweaks: &RenpyTweaks) -> HashMap<String, String> {
    let mut m = HashMap::new();
    if tweaks.skip_splashscreen {
        m.insert("RENPY_SKIP_SPLASHSCREEN".into(), "1".into());
    }
    if tweaks.force_windowed {
        m.insert("RENPY_DISABLE_FULLSCREEN".into(), "1".into());
    }
    if tweaks.crisp_retina_text {
        m.insert("RENPY_USE_DRAWABLE_RESOLUTION".into(), "1".into());
    }
    if tweaks.disable_joystick {
        m.insert("RENPY_DISABLE_JOYSTICK".into(), "1".into());
    }
    if tweaks.audio_buffer_fix {
        m.insert("RENPY_SOUND_BUFSIZE".into(), "4096".into());
    }
    if tweaks.offline_mode {
        m.insert("RENPY_NO_STEAM".into(), "1".into());
    }
    m
}

/// Generate the Python Ren'Py init script contents for active tweaks.
pub fn generate_script_content(tweaks: &RenpyTweaks) -> String {
    let mut lines = Vec::new();
    lines.push("# VNCove — Engine Tweaks & Annoyance Overrides (auto-generated, safe to delete)".to_string());
    lines.push("init 999 python:".to_string());

    if tweaks.skip_unseen {
        lines.push("    # Allow skipping unseen / unread dialogue".to_string());
        lines.push("    try:".to_string());
        lines.push("        _preferences.skip_unseen = True".to_string());
        lines.push("        config.allow_skipping = True".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.skip_after_choices {
        lines.push("    # Continue skipping after choice menus".to_string());
        lines.push("    try:".to_string());
        lines.push("        _preferences.skip_after_choices = True".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.fast_skip {
        lines.push("    # Turbo / fast skip pacing".to_string());
        lines.push("    try:".to_string());
        lines.push("        config.fast_skipping = True".to_string());
        lines.push("        config.skip_delay = 0".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.instant_text {
        lines.push("    # Instant dialogue display (no typewriter delay)".to_string());
        lines.push("    try:".to_string());
        lines.push("        _preferences.text_cps = 0".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.autosave_on_choice {
        lines.push("    # Quicksave / autosave before branching choices".to_string());
        lines.push("    try:".to_string());
        lines.push("        config.autosave_on_choice = True".to_string());
        lines.push("        config.has_quicksave = True".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.restore_rollback {
        lines.push("    # Force-restore rollback & backlog scrollback".to_string());
        lines.push("    try:".to_string());
        lines.push("        config.rollback_enabled = True".to_string());
        lines.push("        config.rollback_length = 512".to_string());
        lines.push("        config.hard_rollback_limit = 512".to_string());
        lines.push("        config.block_rollback = None".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.extended_history {
        lines.push("    # Extended backlog history (1000 lines)".to_string());
        lines.push("    try:".to_string());
        lines.push("        config.history_length = 1000".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.developer_tools {
        lines.push("    # Unlock developer console (Shift+O) and menu (Shift+D)".to_string());
        lines.push("    try:".to_string());
        lines.push("        config.developer = True".to_string());
        lines.push("        config.console = True".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.bypass_hard_pauses {
        lines.push("    # Prevent unskippable pauses from locking input".to_string());
        lines.push("    try:".to_string());
        lines.push("        _shelf_orig_pause = renpy.pause".to_string());
        lines.push("        def _shelf_safe_pause(delay=None, music=None, hard=False, checkpoint=None):".to_string());
        lines.push("            return _shelf_orig_pause(delay=delay, music=music, hard=False, checkpoint=checkpoint)".to_string());
        lines.push("        renpy.pause = _shelf_safe_pause".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.dyslexic_font {
        lines.push("    # OpenDyslexic accessibility font override".to_string());
        lines.push("    try:".to_string());
        lines.push("        _preferences.font_transform = 'opendyslexic'".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
        lines.push("    try:".to_string());
        lines.push("        gui.text_font = '_OpenDyslexic3-Regular.ttf'".to_string());
        lines.push("        gui.name_font = '_OpenDyslexic3-Regular.ttf'".to_string());
        lines.push("        gui.interface_font = '_OpenDyslexic3-Regular.ttf'".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.larger_text {
        lines.push("    # Scale up dialogue and name font sizes (+25%)".to_string());
        lines.push("    try:".to_string());
        lines.push("        if hasattr(gui, 'text_size') and gui.text_size:".to_string());
        lines.push("            gui.text_size = int(gui.text_size * 1.25)".to_string());
        lines.push("        if hasattr(gui, 'name_text_size') and gui.name_text_size:".to_string());
        lines.push("            gui.name_text_size = int(gui.name_text_size * 1.20)".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.high_contrast_text {
        lines.push("    # High-contrast text outlines (prevent text washout over bright CGs)".to_string());
        lines.push("    try:".to_string());
        lines.push("        gui.text_outlines = [(2, '#000000', 0, 0)]".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.solid_textbox {
        lines.push("    # Opaque dialogue box background to stop busy art bleedthrough".to_string());
        lines.push("    try:".to_string());
        lines.push("        style.window.background = Frame(Solid('#000000ee'), 12, 12)".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    if tweaks.auto_forward_pacing {
        lines.push("    # Comfortable auto-forward reading pacing".to_string());
        lines.push("    try:".to_string());
        lines.push("        _preferences.afm_time = 15".to_string());
        lines.push("        config.afm_bonus = 25".to_string());
        lines.push("    except Exception:".to_string());
        lines.push("        pass".to_string());
    }

    lines.push("".to_string());
    lines.join("\n")
}

/// Apply tweaks by injecting `game/00_shelf_tweaks.rpy` or cleaning it up if disabled.
pub fn apply_tweaks(game_path: &Path, tweaks: &RenpyTweaks) -> Result<(), String> {
    let project_root = super::project::find_project_root(game_path)
        .unwrap_or_else(|_| game_path.to_path_buf());
    let game_dir = project_root.join("game");
    let files = GameFiles::title(game_path);

    if !files.is_dir(&game_dir) {
        return Ok(()); // Non-standard or loose structure; env vars still take effect
    }

    let rpy_path = game_dir.join(SCRIPT_NAME);
    let rpyc_path = game_dir.join(SCRIPT_BYTECODE);

    if tweaks.has_script_tweaks() {
        let content = generate_script_content(tweaks);
        if files.read_to_string(&rpy_path).is_ok_and(|now| now == content) {
            return Ok(());
        }
        files
            .write(&rpy_path, content.as_bytes())
            .map_err(|e| format!("Failed to write {SCRIPT_NAME}: {e}"))?;
        // Remove stale compiled bytecode so Ren'Py evaluates the updated script
        let _ = files.remove_file(&rpyc_path);
    } else {
        // Clean up when all script-level tweaks are turned off
        let _ = files.remove_file(&rpy_path);
        let _ = files.remove_file(&rpyc_path);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_tweaks() {
        let tweaks = RenpyTweaks::default();
        assert!(!tweaks.has_script_tweaks());
        assert!(!tweaks.is_any_enabled());
        let env = build_env_vars(&tweaks);
        assert!(env.is_empty());
    }

    #[test]
    fn test_env_tweaks() {
        let tweaks = RenpyTweaks {
            skip_splashscreen: true,
            force_windowed: true,
            disable_joystick: true,
            audio_buffer_fix: true,
            offline_mode: true,
            crisp_retina_text: true,
            ..Default::default()
        };
        assert!(!tweaks.has_script_tweaks());
        assert!(tweaks.is_any_enabled());
        let env = build_env_vars(&tweaks);
        assert_eq!(env.get("RENPY_SKIP_SPLASHSCREEN"), Some(&"1".to_string()));
        assert_eq!(env.get("RENPY_DISABLE_FULLSCREEN"), Some(&"1".to_string()));
        assert_eq!(env.get("RENPY_DISABLE_JOYSTICK"), Some(&"1".to_string()));
        assert_eq!(env.get("RENPY_SOUND_BUFSIZE"), Some(&"4096".to_string()));
        assert_eq!(env.get("RENPY_NO_STEAM"), Some(&"1".to_string()));
        assert_eq!(env.get("RENPY_USE_DRAWABLE_RESOLUTION"), Some(&"1".to_string()));
    }

    #[test]
    fn test_script_generation() {
        let tweaks = RenpyTweaks {
            skip_unseen: true,
            restore_rollback: true,
            developer_tools: true,
            ..Default::default()
        };
        assert!(tweaks.has_script_tweaks());
        let script = generate_script_content(&tweaks);
        assert!(script.contains("_preferences.skip_unseen = True"));
        assert!(script.contains("config.rollback_enabled = True"));
        assert!(script.contains("config.developer = True"));
    }
}
