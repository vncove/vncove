//! Story length estimate from a Ren'Py game's own scripts.
//!
//! Counts the words a reader actually sees (dialogue, narration and menu choices) across
//! every story script and converts them to time at [`READING_WORDS_PER_MINUTE`]. The count
//! covers every route and branch, so it is the length of *all* the content, an upper bound
//! for a single playthrough.

use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::Path;

use serde::Serialize;

use super::characters::read_story_scripts;

/// Assumed reading pace. Plain prose is read at roughly 230-250 wpm; a visual novel is
/// slower because every line is click-advanced and interleaved with transitions.
pub const READING_WORDS_PER_MINUTE: u32 = 180;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ScriptLengthEstimate {
    pub word_count: u64,
    pub dialogue_lines: u64,
    pub narration_lines: u64,
    pub choice_count: u64,
    pub script_files: u64,
    pub words_per_minute: u32,
    pub minutes: u64,
}

/// Estimate story length from the `.rpy`/`.rpyc`/`.rpa` scripts under `game_path`. `None` when
/// no readable script text exists (e.g. encrypted or custom-packed archives).
pub fn estimate_script_length(game_path: &Path) -> Option<ScriptLengthEstimate> {
    let (_, scripts) = read_story_scripts(game_path);
    estimate_from_sources(&scripts)
}

/// Estimate from already-loaded script sources. Identical files (a game folder and its
/// `.app` bundle often carry the same scripts) are counted once.
pub fn estimate_from_sources(scripts: &[String]) -> Option<ScriptLengthEstimate> {
    let mut est = ScriptLengthEstimate {
        words_per_minute: READING_WORDS_PER_MINUTE,
        ..Default::default()
    };
    let mut seen: HashSet<u64> = HashSet::new();
    for content in scripts {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut h);
        if !seen.insert(h.finish()) {
            continue;
        }
        let before = est.word_count;
        tally_script(content, &mut est);
        if est.word_count > before {
            est.script_files += 1;
        }
    }
    if est.word_count == 0 {
        return None;
    }
    est.minutes = minutes_for_words(est.word_count);
    Some(est)
}

pub fn minutes_for_words(words: u64) -> u64 {
    if words == 0 {
        return 0;
    }
    words.div_ceil(READING_WORDS_PER_MINUTE as u64).max(1)
}

/// Statements whose indented block holds no story text (code, UI, ATL, translations).
const BLOCK_SKIP: &[&str] = &[
    "python", "screen", "style", "transform", "image", "layeredimage", "translate", "testcase",
    "show", "scene", "hide", "camera", "define", "default", "window", "with",
];

/// Statements that are never a say statement, even with a quoted string on the line.
const STATEMENT_KEYWORDS: &[&str] = &[
    "label", "menu", "if", "elif", "else", "while", "for", "jump", "call", "return", "pass",
    "scene", "show", "hide", "with", "window", "camera", "play", "stop", "queue", "voice",
    "pause", "define", "default", "init", "python", "image", "transform", "screen", "style",
    "translate", "layeredimage", "testcase", "rpy", "old", "new", "set", "at", "onlayer",
    "zorder", "behind", "as", "use", "renpy", "nvl_clear", "import", "from", "try", "except",
    "finally", "class", "def", "global", "assert", "raise", "del", "print", "analytics",
];

#[derive(Clone, Copy)]
enum Kind {
    Dialogue,
    Narration,
}

/// A string literal still open at the end of a line (triple-quoted monologue or a
/// plain string continued on the next line).
struct OpenString {
    delim: &'static str,
    kind: Kind,
    text: String,
}

fn tally_script(content: &str, est: &mut ScriptLengthEstimate) {
    let mut skip_indent: Option<usize> = None;
    let mut open: Option<OpenString> = None;

    for line in content.lines() {
        if let Some(mut o) = open.take() {
            match find_close(line, o.delim) {
                Some(end) => {
                    o.text.push(' ');
                    o.text.push_str(&line[..end]);
                    record(est, o.kind, &o.text);
                }
                None => {
                    o.text.push(' ');
                    o.text.push_str(line);
                    open = Some(o);
                }
            }
            continue;
        }

        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if let Some(si) = skip_indent {
            if indent > si {
                continue;
            }
            skip_indent = None;
        }
        if trimmed.starts_with('$') {
            continue;
        }

        let first: String = trimmed
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let ends_block = strip_trailing_comment(trimmed).trim_end().ends_with(':');

        if ends_block
            && (BLOCK_SKIP.contains(&first.as_str())
                || (first == "init" && trimmed.contains("python")))
        {
            skip_indent = Some(indent);
            continue;
        }
        if STATEMENT_KEYWORDS.contains(&first.as_str()) {
            continue;
        }

        let Some(q) = trimmed.find(['"', '\'']) else {
            continue;
        };

        if q == 0 {
            // `"Narration."`, `"Speaker" "Dialogue."` or a `"Menu choice":`
            match read_string(trimmed) {
                Parsed::Closed { text, rest } => {
                    let rest = rest.trim_start();
                    if rest.starts_with(['"', '\'']) {
                        match read_string(rest) {
                            Parsed::Closed { text, rest } => {
                                if say_tail_ok(rest) {
                                    record(est, Kind::Dialogue, &text)
                                }
                            }
                            Parsed::Open { delim, text } => {
                                open = Some(OpenString { delim, kind: Kind::Dialogue, text })
                            }
                        }
                    } else if strip_trailing_comment(rest).trim_end().ends_with(':') {
                        let words = count_words(&text);
                        if words > 0 {
                            est.choice_count += 1;
                            est.word_count += words;
                        }
                    } else if say_tail_ok(rest) {
                        record(est, Kind::Narration, &text);
                    }
                }
                Parsed::Open { delim, text } => {
                    open = Some(OpenString { delim, kind: Kind::Narration, text })
                }
            }
            continue;
        }

        // `speaker [attributes...] "Dialogue."` — everything before the quote must be bare
        // names, which rules out assignments, calls and expressions.
        let head = &trimmed[..q];
        let is_say_head = !first.is_empty()
            && !first.chars().next().is_some_and(|c| c.is_ascii_digit())
            && head.split_whitespace().all(|tok| {
                tok.chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '@'))
            });
        if !is_say_head {
            continue;
        }
        match read_string(&trimmed[q..]) {
            Parsed::Closed { text, rest } => {
                if say_tail_ok(rest) {
                    record(est, Kind::Dialogue, &text)
                }
            }
            Parsed::Open { delim, text } => {
                open = Some(OpenString { delim, kind: Kind::Dialogue, text })
            }
        }
    }
}

/// What may follow the text of a say statement: nothing, a `with` clause, an `id`, or
/// arguments. Anything else (`"a", "b",` in a multi-line list, `"a" + b`) is code.
fn say_tail_ok(rest: &str) -> bool {
    let rest = strip_trailing_comment(rest).trim();
    rest.is_empty() || rest.starts_with("with ") || rest.starts_with("id ") || rest.starts_with('(')
}

fn record(est: &mut ScriptLengthEstimate, kind: Kind, text: &str) {
    let words = count_words(text);
    if words == 0 {
        return;
    }
    est.word_count += words;
    match kind {
        Kind::Dialogue => est.dialogue_lines += 1,
        Kind::Narration => est.narration_lines += 1,
    }
}

enum Parsed<'a> {
    Closed { text: String, rest: &'a str },
    Open { delim: &'static str, text: String },
}

/// Read the string literal that starts at the beginning of `s`.
fn read_string(s: &str) -> Parsed<'_> {
    let delim: &'static str = if s.starts_with("\"\"\"") {
        "\"\"\""
    } else if s.starts_with("'''") {
        "'''"
    } else if s.starts_with('"') {
        "\""
    } else {
        "'"
    };
    let body = &s[delim.len()..];
    match find_close(body, delim) {
        Some(end) => Parsed::Closed {
            text: body[..end].to_string(),
            rest: &body[end + delim.len()..],
        },
        None => Parsed::Open { delim, text: body.to_string() },
    }
}

/// Byte offset of the first unescaped `delim` in `s`.
fn find_close(s: &str, delim: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let d = delim.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' {
            i += 2;
            continue;
        }
        if bytes[i..].starts_with(d) {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Drop a trailing `# comment` that sits outside any string literal.
fn strip_trailing_comment(s: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in s.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, c) {
            (_, '\\') => escaped = true,
            (Some(q), c) if c == q => quote = None,
            (None, '"') | (None, '\'') => quote = Some(c),
            (None, '#') => return &s[..i],
            _ => {}
        }
    }
    s
}

/// Words a reader sees in a piece of Ren'Py text: text tags (`{b}`, `{w=0.5}`) are dropped,
/// an interpolation (`[player_name]`) counts as one word, and unspaced CJK text counts as
/// one word per two characters.
pub fn count_words(text: &str) -> u64 {
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    clean.push(if n == 'n' { ' ' } else { n });
                }
            }
            '{' => {
                if chars.peek() == Some(&'{') {
                    chars.next();
                } else {
                    for t in chars.by_ref() {
                        if t == '}' {
                            break;
                        }
                    }
                    // Tags sit inside words as often as between them; add no space.
                }
            }
            '[' => {
                if chars.peek() == Some(&'[') {
                    chars.next();
                } else {
                    for t in chars.by_ref() {
                        if t == ']' {
                            break;
                        }
                    }
                    clean.push('x');
                }
            }
            c => clean.push(c),
        }
    }

    let mut words = 0u64;
    for tok in clean.split_whitespace() {
        let cjk = tok.chars().filter(|c| is_cjk(*c)).count() as u64;
        if cjk > 0 {
            words += cjk.div_ceil(2);
        } else if tok.chars().any(|c| c.is_alphanumeric()) {
            words += 1;
        }
    }
    words
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3040..=0x30FF   // hiragana, katakana
        | 0x3400..=0x4DBF // CJK extension A
        | 0x4E00..=0x9FFF // CJK unified
        | 0xAC00..=0xD7AF // hangul
        | 0xF900..=0xFAFF)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r##"# Sample chapter
define e = Character("Pippa", color="#c8ffc8")
default met_pippa = False

init python:
    greeting = "This string is code, not story text."

screen confirm_quit():
    text "Really quit the game?"

define namebox = ConditionSwitch(
    "renpy.variant('small')", "narrator_light_mobile",
    "True", "narrator_light",
)

label start:
    scene bg road with fade
    play music "audio/theme.ogg"
    "The road stretched out ahead, empty and grey." with dissolve
    e "Hello there, [player_name]. Nice to {b}finally{/b} meet you."
    e happy "You came a long way."
    "Stranger" "Mind if I walk with you?"
    $ met_pippa = True
    show text "Chapter One" at truecenter
    menu:
        "Walk together":
            e "Good. Company makes the miles shorter."
        "Go alone" if met_pippa:
            "You nod once and keep walking."
    e """
    This is a longer thought.

    It runs over two paragraphs.
    """
    return
"##;

    #[test]
    fn counts_only_what_the_reader_sees() {
        let est = estimate_from_sources(&[SAMPLE.to_string()]).expect("estimate");
        // narration: 8 + 6 = 14
        // dialogue: 8 + 5 + 6 + 6 + 10 = 35
        // choices: 2 + 2 = 4
        assert_eq!(est.narration_lines, 2);
        assert_eq!(est.dialogue_lines, 5);
        assert_eq!(est.choice_count, 2);
        assert_eq!(est.word_count, 53);
        assert_eq!(est.script_files, 1);
        assert_eq!(est.words_per_minute, READING_WORDS_PER_MINUTE);
        assert_eq!(est.minutes, 1);
    }

    #[test]
    fn words_convert_to_minutes_at_the_stated_pace() {
        assert_eq!(minutes_for_words(0), 0);
        assert_eq!(minutes_for_words(1), 1);
        assert_eq!(minutes_for_words(180), 1);
        assert_eq!(minutes_for_words(181), 2);
        // 90,000 words at 180 wpm is 500 minutes (8h 20m).
        assert_eq!(minutes_for_words(90_000), 500);
    }

    #[test]
    fn identical_scripts_are_counted_once_and_empty_is_none() {
        let once = estimate_from_sources(&[SAMPLE.to_string()]).unwrap();
        let twice = estimate_from_sources(&[SAMPLE.to_string(), SAMPLE.to_string()]).unwrap();
        assert_eq!(once, twice);
        assert!(estimate_from_sources(&[]).is_none());
        assert!(estimate_from_sources(&["label start:\n    scene bg\n    return\n".into()]).is_none());
    }

    #[test]
    fn word_counting_handles_tags_interpolation_and_cjk() {
        assert_eq!(count_words("Hel{i}lo{/i} there"), 2);
        assert_eq!(count_words("Hi [name]!"), 2);
        assert_eq!(count_words("Wait...{w=0.5} what?"), 2);
        assert_eq!(count_words("— ... !"), 0);
        assert_eq!(count_words("She said \\\"no\\\"\\nand left."), 5);
        assert_eq!(count_words("こんにちは世界"), 4);
    }

    #[test]
    fn reads_scripts_from_a_game_folder() {
        let temp = tempfile::tempdir().expect("tempdir");
        let game = temp.path().join("game");
        std::fs::create_dir_all(game.join("tl").join("french")).unwrap();
        std::fs::write(game.join("script.rpy"), SAMPLE).unwrap();
        // Translations repeat the story and must not inflate the count.
        std::fs::write(game.join("tl").join("french").join("script.rpy"), SAMPLE).unwrap();
        let est = estimate_script_length(temp.path()).expect("estimate");
        assert_eq!(est.word_count, 53);

        let compiled_only = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(compiled_only.path().join("game")).unwrap();
        std::fs::write(compiled_only.path().join("game").join("script.rpyc"), b"RENPY RPC2").unwrap();
        assert!(estimate_script_length(compiled_only.path()).is_none());
    }
}
