//! Ren'Py .rpy script parser — extracts translatable dialogue text.
//!
//! Scans `.rpy` source files for dialogue lines (narrator / character)
//! and menu choices, returning them as `TextUnit` entries.

use std::path::Path;

use crate::cores::TextUnit;
use crate::game_files::GameFiles;

/// Scan all `.rpy` files under `game_dir` and extract translatable text.
pub fn extract_from_dir(files: &GameFiles, game_dir: &Path) -> Vec<TextUnit> {
    let mut units = Vec::new();
    let Ok(walk) = files.walk(game_dir) else { return units };
    for entry in walk
        .max_depth(6)
        .into_iter()
        // Ren’Py stores existing translations under game/tl/<language>.
        .filter_entry(|e| e.depth() != 1 || !e.file_name().eq_ignore_ascii_case("tl"))
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("rpy") {
            continue;
        }
        // Skip VNCove-injected files
        let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if fname.starts_with("00shelf_") {
            continue;
        }
        if let Ok(content) = files.read_to_string(path) {
            let rel = path.strip_prefix(game_dir).unwrap_or(path);
            let file_str = rel.to_string_lossy().into_owned();
            extract_from_source(&content, &file_str, &mut units);
        }
    }
    units
}

/// Parse a single .rpy file's content and append text units.
fn extract_from_source(content: &str, file: &str, units: &mut Vec<TextUnit>) {
    let mut current_label: Option<String> = None;
    let mut in_python_block = false;
    let mut python_indent = 0usize;

    for (line_idx, line) in content.lines().enumerate() {
        let line_num = (line_idx + 1) as u32;
        let trimmed = line.trim();

        // Track python block state
        if in_python_block {
            let indent = line.len() - line.trim_start().len();
            if !trimmed.is_empty() && indent <= python_indent {
                in_python_block = false;
            } else {
                continue;
            }
        }

        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Python block entry
        if trimmed == "python:" || trimmed.starts_with("python ") || trimmed == "init python:" || trimmed.starts_with("init python ") {
            in_python_block = true;
            python_indent = line.len() - line.trim_start().len();
            continue;
        }

        // Skip non-dialogue statements
        if is_skip_statement(trimmed) {
            // Track labels for context
            if let Some(label) = parse_label(trimmed) {
                current_label = Some(label);
            }
            continue;
        }

        // Try to extract dialogue or menu text
        if let Some((speaker, text)) = parse_dialogue(trimmed) {
            let id = make_unit_id(file, line_num);
            units.push(TextUnit {
                id,
                source: text,
                file: file.to_string(),
                line: line_num,
                context: match (&current_label, speaker) {
                    (Some(lbl), Some(spk)) => Some(format!("{lbl}/{spk}")),
                    (Some(lbl), None) => Some(lbl.clone()),
                    (None, Some(spk)) => Some(spk),
                    (None, None) => None,
                },
            });
        } else if let Some(choice) = parse_menu_choice(trimmed) {
            let id = make_unit_id(file, line_num);
            units.push(TextUnit {
                id,
                source: choice,
                file: file.to_string(),
                line: line_num,
                context: current_label.as_ref().map(|l| format!("{l}/menu")),
            });
        }
    }
}

/// Check if a line is a non-dialogue Ren'Py statement to skip.
fn is_skip_statement(trimmed: &str) -> bool {
    let starters = [
        "define ", "default ", "image ", "transform ", "screen ",
        "style ", "scene ", "show ", "hide ", "play ", "stop ", "queue ",
        "jump ", "call ", "return", "pass", "if ", "elif ", "else:",
        "else ", "while ", "for ", "with ", "init ", "$ ", "window ",
        "pause", "nvl ", "label ", "menu:", "translate ",
        "voice ", "nvl clear", "show screen ", "hide screen ",
        "extend ", "chapter ",
    ];
    for s in starters {
        if trimmed.starts_with(s) || trimmed == s.trim() {
            return true;
        }
    }
    false
}

/// Parse `label name:` → Some("name").
fn parse_label(trimmed: &str) -> Option<String> {
    let rest = trimmed.strip_prefix("label ")?;
    let name = rest.trim_end_matches(':').trim();
    if name.is_empty() { None } else { Some(name.to_string()) }
}

/// Parse dialogue lines:
/// - `"Text"` → narrator
/// - `character "Text"` → character
/// - `character expression "Text"` → character with expression
fn parse_dialogue(trimmed: &str) -> Option<(Option<String>, String)> {
    // Narrator: starts with quote
    if trimmed.starts_with('"') {
        return extract_quoted_string(trimmed, 0).map(|s| (None, s));
    }

    // Character dialogue: word(s) then quote
    let quote_pos = trimmed.find('"')?;
    if quote_pos == 0 {
        return None;
    }
    let prefix = &trimmed[..quote_pos].trim();
    // Validate prefix is identifier(s)
    if prefix.chars().all(|c| c.is_alphanumeric() || c == '_' || c == ' ') && !prefix.is_empty() {
        let speaker = prefix.split_whitespace().next()?.to_string();
        // Skip voice statements — these are audio file references, not dialogue
        if speaker == "voice" {
            return None;
        }
        return extract_quoted_string(trimmed, quote_pos).map(|s| (Some(speaker), s));
    }
    None
}

/// Parse menu choice: `"Choice text":` (possibly with trailing condition).
fn parse_menu_choice(trimmed: &str) -> Option<String> {
    if !trimmed.starts_with('"') {
        return None;
    }
    // Must end with `:` (possibly after `if condition`)
    if !trimmed.contains("\":") {
        return None;
    }
    extract_quoted_string(trimmed, 0)
}

/// Extract a double-quoted string starting at `start` offset.
/// Escape sequences are resolved so the result matches what Ren'Py passes at runtime.
fn extract_quoted_string(s: &str, start: usize) -> Option<String> {
    let rest = &s[start..];
    if !rest.starts_with('"') {
        return None;
    }
    let inner = &rest[1..];
    let mut result = String::new();
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            // Resolve common Ren'Py/Python escape sequences
            match ch {
                '"' => result.push('"'),
                '\\' => result.push('\\'),
                'n' => result.push('\n'),
                't' => result.push('\t'),
                _ => result.push(ch),
            }
            escaped = false;
        } else if ch == '\\' {
            // Enter escaped mode -- do NOT push the backslash into result
            escaped = true;
        } else if ch == '"' {
            if result.is_empty() {
                return None; // empty string is not translatable
            }
            return Some(result);
        } else {
            result.push(ch);
        }
    }
    None // unterminated
}

/// Generate a deterministic unit ID from file path and line number.
fn make_unit_id(file: &str, line: u32) -> String {
    format!("{}:{}", file.replace('\\', "/"), line)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    fn ignores_existing_localizations_and_injected_scripts() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        fs::create_dir_all(game.join("tl/ja")).unwrap();
        fs::create_dir_all(game.join("chapters")).unwrap();
        for file in ["tl/ja/story.rpy", "00shelf_translate.rpy", "chapters/story.rpy"] {
            fs::write(game.join(file), r#"e "First line""#).unwrap();
        }
        let units = extract_from_dir(&GameFiles::title(game), game);
        assert_eq!(units.len(), 1);
        assert_eq!(units[0].source, "First line");
    }

    #[test]
    fn narrator_dialogue() {
        let line = r#"    "Hello, world!""#;
        let (spk, text) = parse_dialogue(line.trim()).unwrap();
        assert_eq!(spk, None);
        assert_eq!(text, "Hello, world!");
    }

    #[test]
    fn character_dialogue() {
        let line = r#"    e "Hello there!""#;
        let (spk, text) = parse_dialogue(line.trim()).unwrap();
        assert_eq!(spk.as_deref(), Some("e"));
        assert_eq!(text, "Hello there!");
    }

    #[test]
    fn character_with_expression() {
        let line = r#"    e happy "I'm happy!""#;
        let (spk, text) = parse_dialogue(line.trim()).unwrap();
        assert_eq!(spk.as_deref(), Some("e"));
        assert_eq!(text, "I'm happy!");
    }

    #[test]
    fn menu_choice() {
        let line = r#"        "Go to the park":"#;
        let text = parse_menu_choice(line.trim()).unwrap();
        assert_eq!(text, "Go to the park");
    }

    #[test]
    fn skip_statements() {
        assert!(is_skip_statement("scene bg room"));
        assert!(is_skip_statement("show pippa happy"));
        assert!(is_skip_statement("jump start"));
        assert!(is_skip_statement("$ renpy.pause()"));
        assert!(!is_skip_statement(r#""Hello""#));
    }

    #[test]
    fn escape_quote_in_dialogue() {
        let line = r#"e "She said \"hello\" to me.""#;
        let (_, text) = parse_dialogue(line.trim()).unwrap();
        assert_eq!(text, r#"She said "hello" to me."#);
    }

    #[test]
    fn voice_line_is_skipped() {
        assert!(is_skip_statement("voice \"audio/va_001.ogg\""));
    }

    #[test]
    fn extend_is_skipped() {
        assert!(is_skip_statement("extend \"more text\""));
    }

    #[test]
    fn narrator_empty_rejected() {
        assert!(parse_dialogue(r#""""#).is_none());
    }
}
