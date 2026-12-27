//! Gallery storage: list extracted images, directory layout, metadata helpers.
//!
//! Engine-specific archive extractors live in `cores/<engine>/art.rs`.
#![allow(clippy::disallowed_methods, reason = "works in VNCove’s own data folder, which no contained game can write to")]

pub mod duplicates;

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GalleryImage {
    /// Absolute path on disk for the extracted file.
    pub path: String,
    /// File name only.
    pub name: String,
    /// Relative folder under the gallery root (e.g. `images/cg`). Empty if root.
    pub folder: String,
    /// Heuristic category: cg | bg | sprite | event | ui | other.
    pub category: String,
}

pub fn gallery_dir(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("art").join(game_id)
}

/// Character portraits copied out of a game's archives by the cast scan.
pub fn portrait_cache_dir(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("portraits").join(game_id)
}

const IMG_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMG_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

/// Adult / H-scene folders and filenames (scene packs, `/h/`, etc.).
/// Bare `h` is handled separately as an exact path segment so `h12.png` is not an event.
const EVENT_WORDS: &[&str] = &[
    "hcg", "hcgs", "nsfw", "adult", "erotica", "erotic", "sex", "sexual", "fuck", "fucking",
    "wank", "milking", "hentai", "bj", "blowjob", "handy", "hump", "cum", "oral", "anal",
];
/// Lowercase folders that look like cast ids but are shared / scene roots.
const RESERVED_NON_CAST: &[&str] = &[
    "special", "extra", "extras", "bonus", "gallery", "snapshots", "intro", "splash", "kitchen",
    "menu", "shared", "common", "misc", "phone", "static", "archive", "images", "image", "art",
    // Lowercase scene-pack leaves that otherwise look like cast ids (`dor/strip`).
    "strip", "date", "kiss", "shower", "sauna", "massage", "epilogue", "prologue",
];
/// Explicit CG / event-art folders across common Ren'Py layouts.
const CG_WORDS: &[&str] = &[
    "cg", "cgs", "ev", "event", "events", "ending", "endings", "scene", "scenes", "fullart",
    "fullarts", "still", "stills", "cutin", "cutins", "illustration", "illustrations",
];
const BG_WORDS: &[&str] = &[
    "bg", "bgs", "background", "backgrounds", "backdrop", "backdrops", "location", "locations",
];
/// Layer / expression packs that live *inside* a character tree (clothes/face/portrait).
const SPRITE_PART_WORDS: &[&str] = &[
    "clothes", "clothing", "outfit", "outfits", "face", "faces", "portrait", "portraits", "base",
    "expression", "expressions", "body", "bodies", "hair", "eyes", "mouth", "mouths", "accessories",
    "eye", "brow", "brows", "eyebrows", "bangs", "accessory", "heads", "head",
    "layer", "layers", "other",
];
/// Top-level sprite / cast folders (`images/sprites`, `images/characters`, `art/character`).
const SPRITE_ROOT_WORDS: &[&str] = &[
    "sprite", "sprites", "char", "character", "characters", "actor", "actors", "cast", "bust",
    "busts",
];
const UI_WORDS: &[&str] = &[
    "gui", "ui", "button", "buttons", "frame", "frames", "menu", "menus", "interface", "hud",
    "icon", "icons", "cursor", "cursors", "textbox", "namebox", "scrollbar", "slot", "slots",
    "confirm", "preference", "preferences", "nvl", "emoji", "emote", "emotes",
    "hotspot", "hotspots",
];
/// Filename chrome that looks like "bg" but is UI (portrait frames, slot backs).
/// Keep this tight — bare `idle` is a common sprite pose name.
const UI_BG_CHROME_WORDS: &[&str] = &[
    "frame", "frames", "slot", "slots", "button", "buttons", "panel", "panels", "textbox",
    "namebox",
];

fn has_word(tokens: &[String], words: &[&str]) -> bool {
    tokens.iter().any(|t| words.contains(&t.as_str()))
}

/// Event match that also catches glued compounds (`BeachNsfw`, `VandAdultb`).
fn has_event_token(tokens: &[String]) -> bool {
    if has_word(tokens, EVENT_WORDS) {
        return true;
    }
    for t in tokens {
        for e in EVENT_WORDS {
            if e.len() >= 4 && t.len() > e.len() && t.contains(e) {
                return true;
            }
        }
    }
    false
}

/// Split a path segment into lowercase word tokens.
/// Breaks on non-alphanumeric chars and CamelCase (`FullArt` → `full`, `art`; `BGCooking` → `bg`, `cooking`).
/// Also keeps the undivided alphanumeric form (`fullart`) so compound folder names still match.
fn word_tokens(segment: &str) -> Vec<String> {
    let mut raw: Vec<String> = Vec::new();
    for piece in segment.split(|c: char| !c.is_ascii_alphanumeric()) {
        if piece.is_empty() {
            continue;
        }
        let chars: Vec<char> = piece.chars().collect();
        let mut start = 0usize;
        for i in 1..chars.len() {
            let prev = chars[i - 1];
            let cur = chars[i];
            let boundary = (prev.is_ascii_lowercase() && cur.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && cur.is_ascii_uppercase()
                    && chars.get(i + 1).map(|n| n.is_ascii_lowercase()).unwrap_or(false))
                || (prev.is_ascii_alphabetic() && cur.is_ascii_digit())
                || (prev.is_ascii_digit() && cur.is_ascii_alphabetic());
            if boundary {
                raw.push(chars[start..i].iter().collect());
                start = i;
            }
        }
        raw.push(chars[start..].iter().collect());
    }
    let mut tokens: Vec<String> = raw
        .into_iter()
        .map(|t| {
            t.to_ascii_lowercase()
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .to_string()
        })
        .filter(|t| !t.is_empty())
        .collect();
    let whole = segment
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let whole = whole
        .trim_end_matches(|c: char| c.is_ascii_digit())
        .to_string();
    if !whole.is_empty() && !tokens.iter().any(|t| t == &whole) {
        tokens.push(whole);
    }
    tokens
}

/// `BGFoo`, `bg_room`, `cg01_…` style stems used by many VNs for loose archive dumps.
fn stem_has_prefix(stem: &str, prefix: &str) -> bool {
    // A name in another script may have no character that ends there.
    let Some((start, rest)) = stem.split_at_checked(prefix.len()) else { return false };
    if !start.eq_ignore_ascii_case(prefix) {
        return false;
    }
    let Some(next) = rest.chars().next() else { return true };
    next == '_' || next == '-' || next.is_ascii_uppercase() || next.is_ascii_digit()
}

/// Exact wardrobe / expression folder (`clothes`, `face`) — not `Sorrel_Date_Clothes`.
pub(crate) fn is_exact_sprite_part_folder(name: &str) -> bool {
    let norm: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if SPRITE_PART_WORDS.contains(&norm.as_str()) {
        return true;
    }
    let tokens = word_tokens(name);
    tokens.len() == 1 && SPRITE_PART_WORDS.contains(&tokens[0].as_str())
}

/// Strong signals from a directory name. Excludes cast/sprite *roots* so scene packs
/// under `art/character/<id>/<SceneName>/` can still classify from the filename
/// (`03_Scene.png`) instead of collapsing to sprite via the outer `character/` folder.
fn category_from_dir_strong(dir: &str) -> Option<&'static str> {
    let tokens = word_tokens(dir);
    if has_event_token(&tokens) {
        return Some("event");
    }
    if has_word(&tokens, CG_WORDS) {
        return Some("cg");
    }
    // UI before BG/sprite so `portrait_frame_bg` and `emoji/` don't become backgrounds/sprites.
    if has_word(&tokens, UI_WORDS) {
        return Some("ui");
    }
    if has_word(&tokens, BG_WORDS) {
        return Some("bg");
    }
    if is_exact_sprite_part_folder(dir) {
        return Some("sprite");
    }
    None
}

/// Filename strong signals — no wardrobe-part words (those belong to folder names).
fn category_from_file_strong(tokens: &[String]) -> Option<&'static str> {
    if has_event_token(tokens) {
        return Some("event");
    }
    if has_word(tokens, CG_WORDS) {
        return Some("cg");
    }
    if has_word(tokens, UI_WORDS) {
        return Some("ui");
    }
    if has_word(tokens, BG_WORDS) {
        return Some("bg");
    }
    None
}

/// Scene-pack plate names living inside cast folders (`BG.png`, `00_Background.png`,
/// `04B_00_BG.png`). These are environment layers, not character art — even under
/// `art/character/mord/MordanShower/`.
pub fn is_scene_background_filename(stem: &str) -> bool {
    let tokens = word_tokens(stem);
    if has_word(&tokens, UI_BG_CHROME_WORDS) {
        return false;
    }
    // `slot_idle_background` / hover plates are UI, not scene BGs.
    if has_word(&tokens, &["hover", "idle"]) && has_word(&tokens, &["background", "backgrounds", "bg"])
    {
        return false;
    }
    if has_word(&tokens, &["background", "backgrounds", "backdrop", "backdrops"]) {
        return true;
    }
    // A dedicated `bg` / `bg_a` token (from `00_BG`, `BG_A`, `04B_00_BG`).
    if tokens.iter().any(|t| t == "bg" || (t.starts_with("bg") && t.len() <= 3)) {
        return true;
    }
    stem_has_prefix(stem, "bg")
}

/// Classify for Art Shelf filters from a relative path string.
///
/// Matches whole path tokens (so `character/` is not a substring trap inside unrelated names).
/// The folder nearest the file wins over outer wrappers (e.g. `images.rpa` / `art/`), then the
/// filename. Handles common layouts:
/// - `images/{cgs,backgrounds,sprites}` (classic Ren'Py)
/// - `images/{FullArt,bg,characters}`
/// - `art/character/<id>/{clothes,face,portrait}` beside scene packs
pub fn classify_category(rel: &str) -> String {
    let normalized = rel.replace('\\', "/");
    let mut segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    let file = segments.pop().unwrap_or("");
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let file_tokens = word_tokens(stem);

    // 0. Explicit scene plates win over the cast/event folder they live in.
    //    Visually these are empty rooms (shower, bathroom, living room), not sprites.
    if is_scene_background_filename(stem) {
        return "bg".into();
    }
    // Portrait frame / slot chrome filenames beat a parent `portrait/` sprite folder.
    if has_word(&file_tokens, UI_WORDS) || has_word(&file_tokens, UI_BG_CHROME_WORDS) {
        return "ui".into();
    }
    // In-game gallery chrome (`vand_cg_hover`, `characters_idle`, `*_locked`) and dev scraps.
    let in_gallery = segments.iter().any(|d| d.eq_ignore_ascii_case("gallery"));
    let has_tok = |w: &str| file_tokens.iter().any(|t| t == w);
    if has_tok("hover")
        || (has_tok("idle") && (in_gallery || has_tok("cg") || has_tok("characters") || has_tok("part")))
        || (has_tok("locked") && (in_gallery || has_tok("cg") || has_tok("character") || has_tok("characters")))
    {
        return "ui".into();
    }
    let stem_lower = stem.to_ascii_lowercase();
    if stem_lower.starts_with("deleteme") || stem_lower == "areas" {
        return "ui".into();
    }

    // 1. Adult / H-scene wins anywhere in the path so `Wren_Adult_3/Scene_2/…`
    //    stays event even when a nearer `Scene_*` folder looks like a CG.
    for dir in &segments {
        if dir.eq_ignore_ascii_case("h") || has_event_token(&word_tokens(dir)) {
            return "event".into();
        }
    }
    if stem.eq_ignore_ascii_case("h") || has_event_token(&file_tokens) {
        return "event".into();
    }

    // 2. Nearest strong folder signal (clothes / cgs / gui / …).
    for dir in segments.iter().rev() {
        if let Some(cat) = category_from_dir_strong(dir) {
            return cat.into();
        }
    }

    // 3. Filename signals — lets `…/Sorrel_PierKiss/03_Scene.png` become cg
    //    even though an outer `character/` folder exists.
    if let Some(cat) = category_from_file_strong(&file_tokens) {
        return cat.into();
    }
    if has_word(&file_tokens, SPRITE_ROOT_WORDS) {
        return "sprite".into();
    }
    if stem_has_prefix(stem, "cg") || stem_has_prefix(stem, "ev") {
        return "cg".into();
    }

    // 4. Outer cast/sprite roots (`images/sprites`, `images/characters`, `art/character`).
    for dir in segments.iter().rev() {
        let t = word_tokens(dir);
        if !has_word(&t, SPRITE_ROOT_WORDS) {
            continue;
        }
        // `art/character/<id>/<ScenePack>/`: singular `character` trees nest CG
        // packs beside clothes/face. Plural `characters` / `sprites` trees nest cast
        // folders (Brindlo, captain) that must stay sprites.
        let singular_tree = has_word(&t, &["character", "char"]);
        if singular_tree {
            // Path after the `character` / `char` segment.
            let root_at = segments.iter().rposition(|s| {
                let tok = word_tokens(s);
                has_word(&tok, &["character", "char"]) && !has_word(&tok, &["characters"])
            });
            if let Some(root_at) = root_at {
                let after: Vec<&str> = segments[root_at + 1..].to_vec();
                if after.is_empty() {
                    // `art/character/Thanks.png`
                    return "sprite".into();
                }
                if is_cast_id_folder(after[0]) {
                    // Flat wardrobe: `art/character/sor/head_smile_r.png`
                    if after.len() == 1 {
                        return "sprite".into();
                    }
                    // Nested cast ids (`npc/wendel`) stay sprites; scene packs become CGs.
                    if after.iter().all(|s| is_cast_id_folder(s)) {
                        return "sprite".into();
                    }
                    return "cg".into();
                }
                // Shared roots under character (`special/…`, Title-case packs).
                if let Some(nearest) = after.last() {
                    if !has_word(&word_tokens(nearest), SPRITE_ROOT_WORDS)
                        && !is_exact_sprite_part_folder(nearest)
                    {
                        return "cg".into();
                    }
                }
            }
        }
        return "sprite".into();
    }

    "other".into()
}

/// Short cast folder ids (`sor`, `pel`, `van`, `npc`) — not scene packs like `MordanBanquet`.
/// Codes are lowercase in extracts; CamelCase / Title case names are scene titles.
fn is_cast_id_folder(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 16 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() {
        return false;
    }
    if !bytes[1..].iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        return false;
    }
    if RESERVED_NON_CAST.contains(&name) {
        return false;
    }
    if SPRITE_PART_WORDS.contains(&name) || SPRITE_ROOT_WORDS.contains(&name) {
        return false;
    }
    true
}

/// Heuristic spoiler level classifier mirroring the Character Dossier (0 = safe, 1 = minor, 2 = major).
pub fn classify_spoiler_level(rel: &str, category: &str) -> i32 {
    let normalized = rel.replace('\\', "/");
    let mut segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    let file = segments.pop().unwrap_or("");
    let stem = file.rsplit_once('.').map(|(s, _)| s).unwrap_or(file);
    let mut all_tokens = word_tokens(stem);
    for dir in &segments {
        all_tokens.extend(word_tokens(dir));
    }

    let major = [
        "true", "bad", "ending", "endings", "epilogue", "hcg", "nsfw", "adult", "climax",
        "spoiler", "sex", "fuck", "wank", "milking",
    ];
    let exact_h = segments.iter().any(|s| s.eq_ignore_ascii_case("h"))
        || stem.eq_ignore_ascii_case("h");
    if has_word(&all_tokens, &major)
        || has_event_token(&all_tokens)
        || exact_h
        || category == "event"
    {
        2
    } else if category == "cg" || has_word(&all_tokens, &["cg", "cgs", "scene", "scenes", "fullart"]) {
        1
    } else {
        0
    }
}

/// Read image dimensions without requiring external image decode libraries.
pub fn inspect_image_dimensions(path: &Path) -> (Option<i32>, Option<i32>) {
    let mut file = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return (None, None),
    };
    let mut buf = [0u8; 32];
    let n = match file.read(&mut buf) {
        Ok(n) => n,
        Err(_) => return (None, None),
    };
    // PNG
    if n >= 24 && &buf[0..8] == b"\x89PNG\r\n\x1a\n" && &buf[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([buf[16], buf[17], buf[18], buf[19]]) as i32;
        let h = u32::from_be_bytes([buf[20], buf[21], buf[22], buf[23]]) as i32;
        return (Some(w), Some(h));
    }
    // GIF
    if n >= 10 && (&buf[0..6] == b"GIF87a" || &buf[0..6] == b"GIF89a") {
        let w = u16::from_le_bytes([buf[6], buf[7]]) as i32;
        let h = u16::from_le_bytes([buf[8], buf[9]]) as i32;
        return (Some(w), Some(h));
    }
    // WebP
    if n >= 30 && &buf[0..4] == b"RIFF" && &buf[8..12] == b"WEBP" {
        if &buf[12..16] == b"VP8 " && n >= 30 {
            let w = (u16::from_le_bytes([buf[26], buf[27]]) & 0x3fff) as i32;
            let h = (u16::from_le_bytes([buf[28], buf[29]]) & 0x3fff) as i32;
            return (Some(w), Some(h));
        } else if &buf[12..16] == b"VP8L" && n >= 25 {
            let b1 = buf[21] as u32;
            let b2 = buf[22] as u32;
            let b3 = buf[23] as u32;
            let b4 = buf[24] as u32;
            let w = 1 + ((b1 | ((b2 & 0x3f) << 8)) as i32);
            let h = 1 + (((b2 >> 6) | (b3 << 2) | ((b4 & 0x0f) << 10)) as i32);
            return (Some(w), Some(h));
        } else if &buf[12..16] == b"VP8X" && n >= 30 {
            let w = 1 + (buf[24] as i32 | ((buf[25] as i32) << 8) | ((buf[26] as i32) << 16));
            let h = 1 + (buf[27] as i32 | ((buf[28] as i32) << 8) | ((buf[29] as i32) << 16));
            return (Some(w), Some(h));
        }
    }
    // JPEG
    if n >= 2 && buf[0] == 0xFF && buf[1] == 0xD8 {
        let mut full_buf = Vec::new();
        let _ = file.seek(SeekFrom::Start(0));
        let _ = file.take(4096).read_to_end(&mut full_buf);
        let mut idx = 2;
        while idx + 8 < full_buf.len() {
            if full_buf[idx] != 0xFF {
                idx += 1;
                continue;
            }
            let marker = full_buf[idx + 1];
            if marker == 0xC0 || marker == 0xC1 || marker == 0xC2 {
                let h = u16::from_be_bytes([full_buf[idx + 5], full_buf[idx + 6]]) as i32;
                let w = u16::from_be_bytes([full_buf[idx + 7], full_buf[idx + 8]]) as i32;
                return (Some(w), Some(h));
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if idx + 3 < full_buf.len() {
                let len = u16::from_be_bytes([full_buf[idx + 2], full_buf[idx + 3]]) as usize;
                idx += 2 + len;
            } else {
                break;
            }
        }
    }
    (None, None)
}

pub fn inspect_file_size(path: &Path) -> Option<i64> {
    fs::metadata(path).map(|m| m.len() as i64).ok()
}

pub fn list_gallery(app_data: &Path, game_id: &str) -> Result<Vec<GalleryImage>, String> {
    let dir = gallery_dir(app_data, game_id);
    if !dir.exists() {
        return Ok(vec![]);
    }
    let mut out = Vec::new();
    for entry in WalkDir::new(&dir)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file() && is_image(e.path()))
        .take(8_000)
    {
        let path = entry.path();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let rel = path
            .strip_prefix(&dir)
            .map(|r| r.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| name.clone());
        let folder = Path::new(&rel)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .filter(|s| !s.is_empty() && s != ".")
            .unwrap_or_default();
        let category = classify_category(&rel);
        out.push(GalleryImage {
            path: path.to_string_lossy().into_owned(),
            name,
            folder,
            category,
        });
    }
    out.sort_by(|a, b| {
        a.folder
            .cmp(&b.folder)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok(out)
}

/// Remove gallery for a game.
pub fn purge_gallery(app_data: &Path, game_id: &str) {
    for dir in [gallery_dir(app_data, game_id), portrait_cache_dir(app_data, game_id)] {
        if dir.exists() {
            let _ = fs::remove_dir_all(dir);
        }
    }
}

/// Bump when category or cast-linking heuristics change so libraries reclassify once.
pub const ART_CLASSIFY_VERSION: u32 = 8;

/// Cast member keys used when linking gallery images to characters.
#[derive(Debug, Clone)]
pub struct ArtCastMember {
    pub id: String,
    pub name: String,
    pub aliases: Option<String>,
    /// Character notes may include `Ren'Py var: Mord` from the cast scan.
    pub notes: Option<String>,
}

/// Precomputed match keys for one cast member (build once per reclassify pass).
#[derive(Debug, Clone)]
pub struct PreparedCastMember {
    pub id: String,
    pub name: String,
    pub keys: Vec<(String, u16)>,
}

impl PreparedCastMember {
    pub fn from_member(member: &ArtCastMember) -> Self {
        Self {
            id: member.id.clone(),
            name: member.name.clone(),
            keys: collect_match_keys(member),
        }
    }
}

/// Strip punctuation / accents so `Zoéline` and folder `zoeline` compare equal.
fn normalize_key(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'ñ' => 'n',
            'ç' => 'c',
            _ => c.to_ascii_lowercase(),
        })
        .filter(|c| c.is_ascii_alphanumeric())
        .collect()
}

/// Pull `Ren'Py var: Mord` (and similar) out of character notes.
pub fn extract_renpy_var(notes: &str) -> Option<String> {
    let lower = notes.to_ascii_lowercase();
    let marker = "ren'py var:";
    let idx = lower.find(marker)?;
    let after = notes[idx + marker.len()..].trim_start();
    let var = after
        .split(|c: char| c.is_whitespace() || c == '|' || c == ',' || c == ';')
        .next()
        .unwrap_or("")
        .trim();
    if var.is_empty() {
        return None;
    }
    Some(var.to_string())
}

/// Public wrapper for DB reclassify — clear stale cast links under a folder code.
pub fn cast_folder_code_for_reclassify(rel: &str) -> Option<String> {
    cast_folder_code(rel)
}

/// Folder code sitting directly under a cast root (`art/character/mord/...` → `mord`).
fn cast_folder_code(rel: &str) -> Option<String> {
    let normalized = rel.replace('\\', "/");
    let segments: Vec<&str> = normalized.split('/').filter(|s| !s.is_empty()).collect();
    for (i, seg) in segments.iter().enumerate() {
        let tokens = word_tokens(seg);
        if !tokens
            .iter()
            .any(|t| matches!(t.as_str(), "character" | "characters" | "sprite" | "sprites" | "char" | "cast"))
        {
            continue;
        }
        let next = segments.get(i + 1)?;
        // Skip part packs that are not a cast id (`clothes` under a wrongly nested tree).
        let next_tokens = word_tokens(next);
        if has_word(&next_tokens, SPRITE_PART_WORDS) || has_word(&next_tokens, UI_WORDS) {
            return None;
        }
        let code = normalize_key(next);
        if code.is_empty() {
            return None;
        }
        return Some(code);
    }
    None
}

fn var_base_key(var: &str) -> String {
    // `Vand_pr`, `Kit_b`, `PelDad_b2` → keep the leading identity token.
    let head = var.split('_').next().unwrap_or(var);
    normalize_key(head)
}

const SKIP_NAME_KEYS: &[&str] = &[
    "the", "and", "protagonist", "player", "mc", "protag", "mr", "ms", "mrs", "sr", "jr",
    "teacher", "principal", "nurse", "guard", "narrator",
    // Path roots / asset vocabulary — never treat these as cast ids (a speaker variable `Art` ≠ folder `art/`).
    "art", "image", "images", "sprite", "sprites", "char", "character", "characters", "cast",
    "actor", "actors", "bust", "busts", "gui", "ui", "archive", "bg", "bgs", "cg", "cgs",
    "event", "events", "scene", "scenes", "other", "special", "phone", "monster", "static",
];

fn collect_match_keys(member: &ArtCastMember) -> Vec<(String, u16)> {
    let mut keys: Vec<(String, u16)> = Vec::new();
    let push = |keys: &mut Vec<(String, u16)>, raw: &str, score: u16, min_len: usize| {
        let k = normalize_key(raw);
        if k.len() < min_len || SKIP_NAME_KEYS.contains(&k.as_str()) {
            return;
        }
        if !keys.iter().any(|(existing, _)| existing == &k) {
            keys.push((k, score));
        }
    };

    let full = normalize_key(&member.name);
    if full.len() >= 3 {
        push(&mut keys, &member.name, 100, 3);
    }
    for word in member.name.split_whitespace() {
        if word.ends_with("'s") || word.ends_with('’') {
            continue;
        }
        push(&mut keys, word, 80, 3);
    }
    if let Some(ref aliases) = member.aliases {
        for a in aliases.split(',') {
            push(&mut keys, a.trim(), 90, 3);
        }
    }
    if let Some(ref notes) = member.notes {
        if let Some(var) = extract_renpy_var(notes) {
            let base = var_base_key(&var);
            // Short variables (`Mord`, `Pel`, `pib`) are high-value folder codes.
            if base.len() >= 2
                && !SKIP_NAME_KEYS.contains(&base.as_str())
                && !keys.iter().any(|(existing, _)| existing == &base)
            {
                keys.push((base, 70));
            }
        }
    }
    keys
}

/// Link a gallery relative path to a cast member when the category is cast art.
/// Prefers the cast-folder code (`mord`, `pib`, `Brindlo`) over loose name substrings.
pub fn match_art_character(
    rel: &str,
    category: &str,
    cast: &[ArtCastMember],
) -> Option<(String, String)> {
    let prepared: Vec<PreparedCastMember> = cast.iter().map(PreparedCastMember::from_member).collect();
    match_art_character_prepared(rel, category, &prepared)
}

/// Same as [`match_art_character`] but reuses precomputed keys (hot path for reclassify).
pub fn match_art_character_prepared(
    rel: &str,
    category: &str,
    cast: &[PreparedCastMember],
) -> Option<(String, String)> {
    if !matches!(category, "sprite" | "cg" | "event") {
        return None;
    }
    let normalized = rel.replace('\\', "/");
    let stem = Path::new(&normalized)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if is_scene_background_filename(stem) {
        return None;
    }

    let folder_code = cast_folder_code(&normalized);
    let path_tokens: std::collections::HashSet<String> = normalized
        .split('/')
        .flat_map(word_tokens)
        .collect();
    let segments: Vec<String> = normalized
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| normalize_key(s.trim_end_matches(|c: char| !c.is_ascii_alphanumeric())))
        .filter(|s| !s.is_empty())
        .collect();
    let stem_key = normalize_key(stem);

    let mut best: Option<(u16, &PreparedCastMember)> = None;
    let mut tie = false;

    for member in cast {
        if member.keys.is_empty() {
            continue;
        }
        let mut score = 0u16;

        if let Some(ref code) = folder_code {
            for (key, weight) in &member.keys {
                if code == key {
                    // Exact cast-folder id beat everything else (`mord`↔Mord, `pib`↔Pib).
                    score = score.max(200 + *weight + key.len() as u16);
                } else if *weight >= 80
                    && code.len() >= 2
                    && key.starts_with(code.as_str())
                {
                    // Name/alias prefixes: `vand`→Vandrel, `ba`→Baron, `sor`→Sorrel.
                    // Prefer the shortest extension so `ba` picks Baron over Cordelia.
                    let delta = key.len() - code.len();
                    if delta > 0 && delta <= 4 {
                        score = score.max(150 + code.len() as u16 * 2 - delta as u16);
                    }
                } else if *weight < 80
                    && key.len() >= 2
                    && code.starts_with(key.as_str())
                {
                    // Short Ren'Py vars that seed longer folder codes (`So`→`sor`).
                    let delta = code.len() - key.len();
                    if delta > 0 && delta <= 2 {
                        score = score.max(135 + key.len() as u16);
                    }
                }
            }
        }

        // Token / segment hits for names that appear in scene packs (`MordanBanquet`, `Sorrel_Date`).
        for (key, weight) in &member.keys {
            if key.len() < 3 {
                continue;
            }
            if segments.iter().any(|s| s == key) || path_tokens.contains(key) {
                score = score.max(100 + *weight / 2 + key.len() as u16);
            } else if stem_key.starts_with(key.as_str()) {
                score = score.max(90 + key.len() as u16);
            }
        }

        if score == 0 {
            continue;
        }
        match best {
            None => {
                best = Some((score, member));
                tie = false;
            }
            Some((best_score, _)) if score > best_score => {
                best = Some((score, member));
                tie = false;
            }
            Some((best_score, _)) if score == best_score => {
                tie = true;
            }
            _ => {}
        }
    }

    if tie {
        return None;
    }
    best.map(|(_, m)| (m.id.clone(), m.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artwork_named_in_any_script_is_sorted() {
        for name in ["夏 空.png", "ß.png", "é.png", "cé.png", "背景.png"] {
            let _ = classify_category(name);
            let _ = classify_category(&format!("images/{name}"));
        }
        assert_eq!(classify_category("images/BG_夏.png"), "bg");
    }

    #[test]
    fn classify_classic_renpy_folders() {
        assert_eq!(classify_category("images/cgs/Ch01/sunset.png"), "cg");
        assert_eq!(classify_category("images/backgrounds/lab.png"), "bg");
        assert_eq!(classify_category("images/sprites/marisol/blush.png"), "sprite");
        assert_eq!(classify_category("gui/button/idle.png"), "ui");
        assert_eq!(classify_category("gui/gallery/thumbnails/cg1.png"), "ui");
    }

    #[test]
    fn classify_full_art_layout() {
        assert_eq!(classify_category("images/FullArt/FullArt1.png"), "cg");
        assert_eq!(classify_category("images/bg/room_morning_light_off.webp"), "bg");
        assert_eq!(
            classify_category("images/characters/Brindlo/brindlo_shirt_normal.png"),
            "sprite"
        );
    }

    #[test]
    fn classify_layered_character_tree() {
        // Layer packs under a cast folder stay sprites.
        assert_eq!(
            classify_category("art/character/mord/clothes/shirt.png"),
            "sprite"
        );
        assert_eq!(
            classify_category("art/character/pel/portrait/smile.png"),
            "sprite"
        );
        assert_eq!(classify_category("art/character/ba/face/a.png"), "sprite");
        assert_eq!(classify_category("art/character/Thanks.png"), "sprite");
        // Flat cast wardrobe (Sorrel) — heads/clothes sit on the cast id, not a scene pack.
        assert_eq!(
            classify_category("art/character/sor/head_smile_r.png"),
            "sprite"
        );
        assert_eq!(
            classify_category("art/character/sor/standing_base_r.png"),
            "sprite"
        );
        assert_eq!(
            classify_category("art/character/sor/standing_top_vest_r.png"),
            "sprite"
        );
        // Scene packs / H-scenes are not sprites just because they live under character/.
        assert_eq!(
            classify_category("art/character/mord/MordanAdult/01.png"),
            "event"
        );
        assert_eq!(
            classify_category("art/character/sor/Sorrel_PierKiss/03_Scene.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/mord/Mordan_Sunset/01.png"),
            "cg"
        );
        // CamelCase / Special packs must not be treated as cast-id sprite dumps.
        assert_eq!(
            classify_category("art/character/mord/MordanBanquet/01_Hair.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/van/Special/VandrelMarket_02_RobinHair.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/sor/Sorrel_Date_Clothes/02_RobinHair.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/special/intro/LakeKiss/01.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/special/snapshots/dor/Dorian_01.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/npc/wendel/idle.png"),
            "sprite"
        );
        assert_eq!(
            classify_category("art/character/dor/strip/01_Base.png"),
            "cg"
        );
        assert_eq!(
            classify_category("art/character/dor/DorianNsfw/01.png"),
            "event"
        );
        assert_eq!(
            classify_category("art/character/ba/Wren_Adult_3/Scene_2/01.png"),
            "event"
        );
        assert_eq!(
            classify_category("art/character/pel/Pellam_NsfwEvent/09_Overlay.png"),
            "event"
        );
        assert_eq!(
            classify_category("art/character/van/Special/Vandrelnsfw/05_RobinFaceCalm_Ink.png"),
            "event"
        );
        // Archive BG dumps.
        assert_eq!(classify_category("archive/BGVandrellibrary.png"), "bg");
        assert_eq!(classify_category("archive/BG_Temp2.png"), "bg");
        assert_eq!(classify_category("test/gui/music_room/cover_art.webp"), "ui");
        assert_eq!(classify_category("images/h/scene1.png"), "event");
        // Scene plates inside cast folders are backgrounds, not cast art.
        assert_eq!(
            classify_category("art/character/mord/MordanShower/BG.png"),
            "bg"
        );
        assert_eq!(
            classify_category("art/character/mord/MordanBanquet/00_Background.png"),
            "bg"
        );
        assert_eq!(
            classify_category("art/character/ba/Wren_Adult_3/Scene_2/BG.png"),
            "bg"
        );
        assert_eq!(
            classify_category("art/character/sor/Sorrel_Stargazing/04B_00_BG.png"),
            "bg"
        );
        assert_eq!(
            classify_category("art/character/mord/portrait/portrait_frame_bg.png"),
            "ui"
        );
    }

    #[test]
    fn classify_does_not_substring_trap() {
        // "char" must not match inside unrelated names via bare substring search.
        assert_eq!(classify_category("images/static/chart.png"), "other");
        assert_eq!(classify_category("Music Gallery/song8.png"), "other");
        // Digit-trimmed `h12` must not become the adult folder token `h`.
        assert_ne!(classify_category("images/sprites/emoji/h12.png"), "event");
        // Plural cast trees keep character folders as sprites.
        assert_eq!(
            classify_category("images/characters/Brindlo/brindlo_swim_normal.png"),
            "sprite"
        );
        assert_eq!(
            classify_category("images/sprites/captain/idle.png"),
            "sprite"
        );
        // Emoji overlays are full-frame UI, not cast sprites.
        assert_eq!(
            classify_category("images/sprites/emoji/a1.png"),
            "ui"
        );
        assert_eq!(
            classify_category("images/sprites/emoji/h12.png"),
            "ui"
        );
        // Gallery menu chrome and dev scraps are UI, not CGs.
        assert_eq!(classify_category("gallery/vandrel_cg_hover.png"), "ui");
        assert_eq!(classify_category("gallery/vandrel_cg_idle.png"), "ui");
        assert_eq!(classify_category("gallery/characters_locked.png"), "ui");
        assert_eq!(
            classify_category("art/character/van/Special/Vandrel_ShowerDuet/map_hover_b.png"),
            "ui"
        );
        assert_eq!(
            classify_category("art/character/van/Special/Vandrel_ShowerDuet/deleteme_x.png"),
            "ui"
        );
    }

    #[test]
    fn spoiler_levels_follow_category_and_tokens() {
        assert_eq!(
            classify_spoiler_level("images/sprites/a.png", "sprite"),
            0
        );
        assert_eq!(classify_spoiler_level("images/cgs/Ch01/a.png", "cg"), 1);
        assert_eq!(
            classify_spoiler_level("art/character/mord/MordanAdult/01.png", "event"),
            2
        );
        assert_eq!(
            classify_spoiler_level("images/cg/true_ending.png", "cg"),
            2
        );
    }

    fn cast_with_codes() -> Vec<ArtCastMember> {
        vec![
            ArtCastMember {
                id: "mordan".into(),
                name: "Mordan".into(),
                aliases: Some("Ozric".into()),
                notes: Some("Lines: 1 | Ren'Py var: Mord | Color: #4b8f8c".into()),
            },
            ArtCastMember {
                id: "pellam".into(),
                name: "Pellam".into(),
                aliases: Some("PellamAlias".into()),
                notes: Some("Ren'Py var: Pel | Color: #c04d10".into()),
            },
            ArtCastMember {
                id: "vandrel".into(),
                name: "Vandrel".into(),
                aliases: None,
                notes: Some("Ren'Py var: Vand_pr".into()),
            },
            ArtCastMember {
                id: "sorrel".into(),
                name: "Sorrel".into(),
                aliases: None,
                notes: Some("Ren'Py var: So".into()),
            },
            ArtCastMember {
                id: "tamsin".into(),
                name: "Baron Tamsin".into(),
                aliases: Some("Wren34, Osric, Delvin".into()),
                notes: Some("Ren'Py var: Osr".into()),
            },
            ArtCastMember {
                id: "wendel".into(),
                name: "Wendel".into(),
                aliases: None,
                notes: Some("Ren'Py var: Con".into()),
            },
        ]
    }

    #[test]
    fn match_short_folder_codes() {
        let cast = cast_with_codes();
        let id = |rel: &str, cat: &str| {
            match_art_character(rel, cat, &cast).map(|(id, _)| id)
        };
        assert_eq!(id("art/character/mord/clothes/shirt.png", "sprite").as_deref(), Some("mordan"));
        assert_eq!(id("art/character/pel/portrait/smile.png", "sprite").as_deref(), Some("pellam"));
        assert_eq!(id("art/character/vand/base/base1.png", "sprite").as_deref(), Some("vandrel"));
        assert_eq!(id("art/character/sor/Sorrel_Date_Clothes/a.png", "sprite").as_deref(), Some("sorrel"));
        assert_eq!(id("art/character/ba/clothes/shirt.png", "sprite").as_deref(), Some("tamsin"));
        assert_eq!(id("art/character/mord/MordanAdult/01.png", "event").as_deref(), Some("mordan"));
        // Room plates never attach to cast.
        assert_eq!(id("art/character/mord/MordanShower/BG.png", "bg"), None);
        assert_eq!(id("archive/BGVandrellibrary.png", "bg"), None);
    }

    #[test]
    fn match_accented_names_to_plain_folders() {
        let cast = vec![
            ArtCastMember {
                id: "pib".into(),
                name: "Pib".into(),
                aliases: Some("Thistle".into()),
                notes: Some("Ren'Py var: pib".into()),
            },
            ArtCastMember {
                id: "gorvan".into(),
                name: "Gorvan".into(),
                aliases: None,
                notes: Some("Ren'Py var: m".into()),
            },
            ArtCastMember {
                id: "captain".into(),
                name: "Captain Rowe".into(),
                aliases: None,
                notes: Some("Ren'Py var: cap".into()),
            },
            ArtCastMember {
                id: "fia".into(),
                name: "Fia".into(),
                aliases: None,
                notes: Some("Ren'Py var: k".into()),
            },
        ];
        let id = |rel: &str| match_art_character(rel, "sprite", &cast).map(|(id, _)| id);
        assert_eq!(id("images/sprites/pib/pib_smile.png").as_deref(), Some("pib"));
        assert_eq!(id("images/sprites/gorvan/idle.png").as_deref(), Some("gorvan"));
        assert_eq!(id("images/sprites/captain/idle.png").as_deref(), Some("captain"));
        assert_eq!(id("images/sprites/fia/happy.png").as_deref(), Some("fia"));
        // UI emoji packs stay unlinked even under sprites/.
        assert_eq!(match_art_character("images/sprites/emoji/a1.png", "ui", &cast), None);
    }

    #[test]
    fn match_folders_named_after_the_character() {
        let cast = vec![ArtCastMember {
            id: "brindlo".into(),
            name: "Brindlo".into(),
            aliases: None,
            notes: Some("Ren'Py var: brindlo".into()),
        }];
        assert_eq!(
            match_art_character(
                "images/characters/Brindlo/brindlo_shirt_normal.png",
                "sprite",
                &cast
            )
            .map(|(id, _)| id)
            .as_deref(),
            Some("brindlo")
        );
    }

    #[test]
    fn extract_renpy_var_from_notes() {
        assert_eq!(
            extract_renpy_var("Lines: 12 | Ren'Py var: Mord | Color: #fff").as_deref(),
            Some("Mord")
        );
        assert_eq!(extract_renpy_var("no var here"), None);
    }

    #[test]
    fn match_ignores_path_root_vars_and_handles_accents() {
        // A credits speaker with var `Art` must not claim every `art/...` path.
        let ea = vec![ArtCastMember {
            id: "dessa".into(),
            name: "Dessa".into(),
            aliases: None,
            notes: Some("Ren'Py var: Art".into()),
        }];
        assert_eq!(
            match_art_character("art/character/Thanks.png", "sprite", &ea),
            None
        );
        assert_eq!(
            match_art_character("art/Atrium/marker_base.png", "sprite", &ea),
            None
        );

        // An accented name whose folder has plain letters.
        let accented = vec![ArtCastMember {
            id: "zoeline".into(),
            name: "Zoéline".into(),
            aliases: None,
            notes: Some("Ren'Py var: zo".into()),
        }];
        assert_eq!(
            match_art_character("images/sprites/zoeline/idle.png", "sprite", &accented)
                .map(|(id, _)| id)
                .as_deref(),
            Some("zoeline")
        );
    }
}
