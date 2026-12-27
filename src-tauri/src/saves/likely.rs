//! Which files of a title look like somebody's saves, wherever they are. Nothing is lost by a wrong
//! guess: an update backs up every file that the new version doesn't have. This only tells which of
//! those to name first, and which to keep although the new version has another file in their place.
use std::collections::HashSet;

/// Kinds of files that games are made of, whatever their names say.
const PARTS: &[&str] = &[
    // Programs, scripts and pages
    "app", "asar", "bat", "cmd", "com", "cs", "css", "dll", "dylib", "exe", "gd", "gdc", "h", "htm", "html", "jar", "js", "ks",
    "lua", "map", "mjs", "node", "py", "pyc", "pyd", "pyi", "pyo", "rb", "rpy", "rpyb", "rpyc", "rpym", "rpymc", "sh", "so", "tjs", "ts",
    // Archives and packed data
    "assets", "bundle", "import", "nib", "pak", "pck", "prefab", "resource", "ress", "rgss2a", "rgss3a", "rgssad", "rpa", "scn",
    "tres", "tscn", "unity3d", "xp3",
    // Pictures, sound, video and fonts
    "avif", "bmp", "cur", "flac", "gif", "ico", "jpeg", "jpg", "m4a", "mid", "mkv", "mp3", "mp4", "mpg", "ogg", "ogv", "opus",
    "otf", "png", "psd", "svg", "tga", "ttf", "wav", "webm", "webp", "wmv", "woff", "woff2",
];

/// Pictures, which many games put beside each save.
const PICTURES: &[&str] = &["avif", "bmp", "gif", "jpeg", "jpg", "png", "tga", "webp"];

/// Other names, in letters only, for saves and the folders they are in.
const NAMES: &[&str] = &[
    "auto", "gamedata", "gamestate", "playerprefs", "profile", "profiles", "quick", "slot", "slots", "userdata",
];

/// What the name of a save may have in it.
const WORDS: &[&str] = &["save", "progress", "persistent", "playerdata", "checkpoint", "セーブ", "存档", "存檔", "저장", "세이브"];

fn has_word(name: &str) -> bool {
    WORDS.iter().any(|word| name.contains(word))
}

fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphabetic()).collect::<String>().to_lowercase()
}

fn stem_and_kind(file: &str) -> (&str, String) {
    let (stem, kind) = file.rsplit_once('.').unwrap_or((file, ""));
    (stem, kind.to_ascii_lowercase())
}

fn is_part(file: &str) -> bool {
    PARTS.contains(&stem_and_kind(file).1.as_str())
}

/// Whether the name or the type of a file is that of a save.
pub(super) fn is_named_like_one(file: &str) -> bool {
    let (stem, kind) = stem_and_kind(file);
    let name = letters(stem);
    kind.contains("sav") || ["es3", "kdt", "ksd", "lsd", "sol"].contains(&kind.as_str())
        || !is_part(file) && (has_word(&name) || NAMES.contains(&name.as_str()))
}

/// Of all the files of a title, by their paths in it, those that look like saves.
pub(super) fn likely_saves(files: &[String]) -> HashSet<&str> {
    // The game itself may be in a folder called “Save the Orchard”.
    let mut with_parts = HashSet::new();
    for file in files.iter().filter(|file| is_part(file) && !PICTURES.contains(&stem_and_kind(file).1.as_str())) {
        with_parts.extend(file.match_indices('/').map(|(end, _)| &file[..end]));
    }
    let in_folder = |file: &str| {
        file.match_indices('/').any(|(end, _)| {
            let folder = &file[..end];
            let name = letters(folder.rsplit('/').next().unwrap_or(folder));
            // Whatever is in “Saves” counts, even what looks like a script.
            let is_exact = NAMES.contains(&name.as_str())
                || ["save", "saves", "saved", "savedata", "savedgames", "savefiles", "savegame", "savegames"].contains(&name.as_str());
            is_exact || has_word(&name) && !with_parts.contains(folder)
        })
    };
    let is_likely = |file: &&str| is_named_like_one(file.rsplit('/').next().unwrap_or(file)) || in_folder(file);
    files.iter().map(String::as_str).filter(is_likely).collect()
}
