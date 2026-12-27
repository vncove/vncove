//! Ren'Py translation — extract scripts, apply translations, toggle.
//!
//! Extraction parses `.rpy` dialogue; apply writes a JSON map + injected
//! init script that hooks `config.say_menu_text_filter`.

pub mod extract;
pub mod write;

use crate::game_files::GameFiles;
use crate::cores::{TextUnit, TranslateCtx, TranslateSnapshot, TranslationLayerStatus};

/// Extract translatable text units from game scripts.
pub fn extract_text_units(ctx: &TranslateCtx<'_>) -> Result<Vec<TextUnit>, String> {
    let files = GameFiles::title(ctx.game_path);
    let game_dir = ctx.project_root.join("game");
    if !files.is_dir(&game_dir) {
        return Err(format!(
            "game/ directory not found under {}",
            ctx.project_root.display()
        ));
    }
    Ok(extract::extract_from_dir(&files, &game_dir))
}

/// Write translated strings and inject the runtime hook.
pub fn apply_translation(ctx: &TranslateCtx<'_>) -> Result<TranslateSnapshot, String> {
    write::apply(ctx.game_path, ctx.target_lang, ctx.translated_units)
}

/// Remove the runtime hook (keeps JSON for re-enable).
pub fn disable_translation(ctx: &TranslateCtx<'_>) -> Result<(), String> {
    write::disable(ctx.game_path)
}

pub fn re_enable_translation(
    game_path: &std::path::Path,
    lang: Option<&str>,
) -> Result<TranslateSnapshot, String> {
    write::re_enable(game_path, lang)
}

pub fn layer_status(game_path: &std::path::Path) -> TranslationLayerStatus {
    write::status(game_path)
}
