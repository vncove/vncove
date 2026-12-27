//! Music Shelf storage: list extracted audio tracks, directory layout, metadata helpers.
//!
//! Engine-specific archive extractors live in `cores/<engine>/music.rs`.
#![allow(clippy::disallowed_methods, reason = "works in VNCove’s own data folder, which no contained game can write to")]

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct TrackItem {
    /// Absolute path on disk for the extracted audio file.
    pub path: String,
    /// File name only (e.g. `01_main_theme.ogg`).
    pub name: String,
    /// Human-friendly display title.
    pub title: String,
    /// Relative folder under the music root (e.g. `bgm`, `audio/music`). Empty if root.
    pub folder: String,
    /// Heuristic category: bgm | vocal | voice | sfx | other.
    pub category: String,
    /// File format/extension: ogg | mp3 | opus | wav | flac | m4a | aac.
    pub format: String,
    /// Track duration in seconds if known/extractable.
    pub duration_secs: Option<f32>,
    /// File size in bytes.
    pub size_bytes: u64,
}

pub fn music_dir(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("music").join(game_id)
}

pub const AUDIO_EXT: &[&str] = &["mp3", "ogg", "opus", "wav", "flac", "m4a", "aac", "wma"];

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| AUDIO_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

pub fn is_audio_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    AUDIO_EXT
        .iter()
        .any(|ext| lower.ends_with(&format!(".{ext}")))
}

/// Clean up filenames into human-readable track titles.
pub fn clean_title(name: &str) -> String {
    let stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name);

    // Strip leading track numbers / prefixes like "01. ", "01_", "bgm01_", "track_01 "
    let mut cleaned = stem.trim();
    for prefix in &[
        "bgm_", "bgm-", "bgm", "track_", "track-", "track", "ost_", "ost-", "ost",
    ] {
        if cleaned.to_ascii_lowercase().starts_with(prefix) {
            let rem = &cleaned[prefix.len()..];
            if rem.starts_with('_') || rem.starts_with('-') || rem.starts_with('.') {
                cleaned = rem[1..].trim();
            } else if rem.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                // If it's like bgm01_theme, strip digits and next separator
                let without_digits = rem.trim_start_matches(|c: char| c.is_ascii_digit());
                if without_digits.starts_with('_')
                    || without_digits.starts_with('-')
                    || without_digits.starts_with('.')
                    || without_digits.starts_with(' ')
                {
                    cleaned = without_digits[1..].trim();
                }
            }
        }
    }

    // Strip leading track digits like "01 - ", "01. ", "01 "
    let without_num = cleaned.trim_start_matches(|c: char| c.is_ascii_digit());
    if without_num.starts_with('.')
        || without_num.starts_with('-')
        || without_num.starts_with('_')
        || without_num.starts_with(' ')
    {
        cleaned = without_num.trim_start_matches(|c: char| {
            c == '.' || c == '-' || c == '_' || c == ' '
        });
    }

    // A bare number ("bgm_01" → "01") is not a title; keep the readable full stem instead.
    if cleaned.is_empty() || cleaned.chars().all(|c| c.is_ascii_digit()) {
        cleaned = stem.trim();
    }

    // Replace underscores and dashes with spaces
    let with_spaces = cleaned.replace(['_', '-'], " ");

    // Title case words
    let mut words = Vec::new();
    for word in with_spaces.split_whitespace() {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            let capitalized = format!("{}{}", first.to_uppercase(), chars.as_str());
            words.push(capitalized);
        }
    }

    if words.is_empty() {
        stem.to_string()
    } else {
        words.join(" ")
    }
}

const VOICE_WORDS: &[&str] = &["voice", "voices", "vox", "cv", "vo", "dialogue", "dialog", "speech"];
const VOCAL_WORDS: &[&str] = &[
    "vocal", "vocals", "song", "songs", "op", "ed", "opening", "ending", "insert", "themesong",
];
const BGM_WORDS: &[&str] = &[
    "bgm", "bgms", "music", "musics", "ost", "soundtrack", "soundtracks", "track", "tracks",
    "theme", "themes", "score",
];
const SFX_WORDS: &[&str] = &[
    "sfx", "se", "sound", "sounds", "effect", "effects", "fx", "jingle", "jingles", "system",
    "ui", "gui", "ambient", "ambience", "amb", "env",
];

/// Split a path segment into lowercase word tokens: breaks on any non-alphanumeric
/// character and drops trailing digits, so `bgm01_town-theme` → `bgm`, `town`, `theme`.
fn word_tokens(segment: &str) -> Vec<String> {
    segment
        .to_ascii_lowercase()
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(|t| t.trim_end_matches(|c: char| c.is_ascii_digit()).to_string())
        .filter(|t| !t.is_empty())
        .collect()
}

fn has_word(tokens: &[String], words: &[&str]) -> bool {
    tokens.iter().any(|t| words.contains(&t.as_str()))
}

/// Classify an audio track from its relative path string and file size.
///
/// Matches whole words only (so `soundtrack/` is not `sound`, `loop/` is not `op`,
/// `secret.ogg` is not `se`). The folder nearest the file wins over outer folders
/// (e.g. an `audio.rpa` wrapper), then the filename, then a size heuristic.
pub fn classify_category(rel: &str, file_size: u64) -> String {
    let normalized = rel.replace('\\', "/");
    let mut segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    let file = segments.pop().unwrap_or("");
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let file_tokens = word_tokens(stem);

    for dir in segments.iter().rev() {
        let t = word_tokens(dir);
        if has_word(&t, VOICE_WORDS) {
            return "voice".into();
        }
        if has_word(&t, VOCAL_WORDS) {
            return "vocal".into();
        }
        if has_word(&t, BGM_WORDS) {
            // A theme song living inside the music folder.
            if has_word(&file_tokens, VOCAL_WORDS) {
                return "vocal".into();
            }
            return "bgm".into();
        }
        if has_word(&t, SFX_WORDS) {
            return "sfx".into();
        }
    }

    if has_word(&file_tokens, &["voice", "vox", "cv"]) {
        return "voice".into();
    }
    if has_word(&file_tokens, VOCAL_WORDS) {
        return "vocal".into();
    }
    if has_word(&file_tokens, BGM_WORDS) || file_tokens.first().map(|t| t == "m" || t == "bg").unwrap_or(false) {
        return "bgm".into();
    }
    if has_word(&file_tokens, SFX_WORDS) {
        return "sfx".into();
    }

    // Heuristics based on file size if names are ambiguous:
    // tracks > 300KB are overwhelmingly likely to be BGM/music in VNs.
    if file_size >= 300_000 {
        return "bgm".into();
    }
    // Very small audio files (< 60KB) without BGM names are SFX.
    if file_size < 60_000 {
        return "sfx".into();
    }

    "other".into()
}

/// List previously extracted music tracks for a game.
pub fn list_music(app_data: &Path, game_id: &str) -> Result<Vec<TrackItem>, String> {
    list_music_dir(&music_dir(app_data, game_id))
}

/// List audio tracks under an arbitrary music root.
pub fn list_music_dir(dir: &Path) -> Result<Vec<TrackItem>, String> {
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    for entry in WalkDir::new(dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file() && is_audio(e.path()))
        .take(8_000)
    {
        let path = entry.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rel = path
            .strip_prefix(dir)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());
        let folder = Path::new(&rel)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .filter(|s| !s.is_empty() && s != ".")
            .unwrap_or_default();
        let size_bytes = fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        let category = classify_category(&rel, size_bytes);
        let format = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("ogg")
            .to_ascii_lowercase();
        let title = clean_title(&name);

        out.push(TrackItem {
            path: path.to_string_lossy().into_owned(),
            name,
            title,
            folder,
            category,
            format,
            duration_secs: None,
            size_bytes,
        });
    }

    out.sort_by(|a, b| {
        a.folder
            .cmp(&b.folder)
            .then_with(|| a.title.cmp(&b.title))
            .then_with(|| a.name.cmp(&b.name))
    });

    Ok(out)
}

/// Put a finished extraction in place of the shelf the reader has.
pub fn replace_shelf(staged: &Path, live: &Path) -> Result<(), String> {
    if live.exists() {
        fs::remove_dir_all(live).map_err(|e| format!("Could not replace the existing music shelf: {e}"))?;
    }
    fs::rename(staged, live).map_err(|e| format!("Could not finalize the music shelf: {e}"))
}

/// Remove extracted music for a game.
pub fn purge_music(app_data: &Path, game_id: &str) {
    let dir = music_dir(app_data, game_id);
    if dir.exists() {
        let _ = fs::remove_dir_all(dir);
    }
    let staging = staging_dir(app_data, game_id);
    if staging.exists() {
        let _ = fs::remove_dir_all(staging);
    }
}

/// Scratch directory an extraction writes into before it replaces the live shelf.
pub fn staging_dir(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("music").join(format!(".{game_id}.extracting"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_title() {
        assert_eq!(clean_title("01_morning_sunshine.ogg"), "Morning Sunshine");
        assert_eq!(clean_title("bgm02-town-theme.mp3"), "Town Theme");
        assert_eq!(clean_title("track_03_melancholy.opus"), "Melancholy");
        assert_eq!(clean_title("nostalgia.wav"), "Nostalgia");
        assert_eq!(clean_title("05 - Peaceful Afternoon.ogg"), "Peaceful Afternoon");
    }

    #[test]
    fn test_classify_category() {
        assert_eq!(classify_category("bgm/track01.ogg", 2_000_000), "bgm");
        assert_eq!(classify_category("music/ambient.mp3", 1_500_000), "bgm");
        assert_eq!(classify_category("vocal/opening.ogg", 4_000_000), "vocal");
        assert_eq!(classify_category("voice/ch01_001.ogg", 45_000), "voice");
        assert_eq!(classify_category("sfx/door_open.wav", 20_000), "sfx");
        // Size fallback
        assert_eq!(classify_category("audio/mystery.ogg", 1_200_000), "bgm");
        assert_eq!(classify_category("audio/click.ogg", 15_000), "sfx");
    }

    #[test]
    fn test_classify_matches_whole_words_only() {
        // Substrings that used to misfire.
        assert_eq!(classify_category("audio/soundtrack/calm.ogg", 2_000_000), "bgm");
        assert_eq!(classify_category("audio/loop/secret.ogg", 2_000_000), "bgm");
        assert_eq!(classify_category("music/edge_of_night.ogg", 2_000_000), "bgm");
        assert_eq!(classify_category("bgm/open_sky.ogg", 2_000_000), "bgm");
        assert_eq!(classify_category("unused/pending.ogg", 2_000_000), "bgm");
        // Real markers still work, including numbered ones.
        assert_eq!(classify_category("music/op_theme.ogg", 4_000_000), "vocal");
        assert_eq!(classify_category("audio/se01/hit.ogg", 400_000), "sfx");
        assert_eq!(classify_category("audio\\Voice\\a001.ogg", 400_000), "voice");
        // Nearest folder wins over an archive wrapper folder.
        assert_eq!(classify_category("music/sfx/click.ogg", 400_000), "sfx");
    }

    #[test]
    fn test_clean_title_keeps_numbered_names_readable() {
        assert_eq!(clean_title("bgm_01.ogg"), "Bgm 01");
        assert_eq!(clean_title("07.ogg"), "07");
    }
}
