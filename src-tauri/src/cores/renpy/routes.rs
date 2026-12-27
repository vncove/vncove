//! Draft a route map from a Ren'Py game's own scripts.
//!
//! Reads labels, menus, jumps, calls and returns into a flow graph and proposes routes and
//! the decisions that lead to them. It recognises three shapes of game:
//!
//! * **selector**: a menu (or screen) stores the chosen route in a variable that later
//!   scenes test, e.g. `selectedRoute is Route.Doc`. One route per value.
//! * **endings**: the story forks and stops at several different labels. One route per ending.
//! * **linear**: one path from start to finish, possibly with choices that rejoin.
//!
//! The result is a *proposal* for the reader to review, never written to the library
//! directly: label names are often cryptic and points-based games have no single fork.
//!
//! What the reader has reached comes from Ren'Py's `persistent` file: the labels they have
//! seen for the routes, and the menus they have answered for the choices.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use serde::Serialize;

use super::characters::read_story_scripts_and_menus;
use super::length::count_words;
use super::progress::{choice_key, CompiledMenus, ReadDialogue, SeenLabels, StatementId};

/// A character already known to VNCove, used to name routes and link them to the cast.
#[derive(Debug, Clone, Default)]
pub struct CastMember {
    pub id: String,
    pub name: String,
    /// The character's variable in the script (`e` in `e "Hello"`).
    pub var: Option<String>,
    pub aliases: Vec<String>,
    pub role: String,
}

/// Build the cast the mapper needs from VNCove's character records.
pub fn cast_from_characters(characters: Vec<crate::db::GameCharacter>) -> Vec<CastMember> {
    characters
        .into_iter()
        .map(|c| {
            // The character scan records the script variable as "Ren'Py var: x" in notes.
            let var = c.notes.as_deref().and_then(|n| {
                n.split('|').find_map(|part| part.trim().strip_prefix("Ren'Py var:").map(|v| v.trim().to_string()))
            });
            let mut aliases: Vec<String> = c
                .aliases
                .as_deref()
                .unwrap_or("")
                .split(',')
                .map(|a| a.trim().to_string())
                .filter(|a| !a.is_empty())
                .collect();
            aliases.extend(c.revealed_name.filter(|r| !r.trim().is_empty()));
            CastMember { id: c.id, name: c.name, var, aliases, role: c.role }
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RouteMapStats {
    pub script_files: u32,
    pub labels: u32,
    pub story_labels: u32,
    pub menus: u32,
    pub choices: u32,
    pub endings: u32,
    /// Menus whose choices all lead to the same place and change nothing: left out.
    pub flavour_menus: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProposedRoute {
    pub key: String,
    pub name: String,
    /// `good`, `bad`, `true`, `normal` or `other` (no specific kind).
    pub ending_type: String,
    pub character_id: Option<String>,
    /// `high`, `medium` or `low`.
    pub confidence: String,
    /// Plain-language evidence for the proposal.
    pub reason: String,
    pub labels: u32,
    pub word_count: u64,
    /// Whether the review dialog should tick it by default.
    pub suggested: bool,
    /// How many of `labels` the reader has seen, from the game's own progress file.
    pub seen_labels: u32,
    /// The reader has reached the end of this route (one of its last scenes was seen).
    pub finished: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ProposedDecision {
    pub key: String,
    pub choice_text: String,
    pub prompt: Option<String>,
    /// `good`, `bad`, `route_lock` or `neutral`.
    pub effect: String,
    pub outcome: Option<String>,
    pub route_key: Option<String>,
    pub character_id: Option<String>,
    pub label: String,
    /// "Day 12" / "Chapter 3" worked out from the scene name; empty when it says nothing.
    pub group: String,
    /// The reader has certainly been offered this choice (from the game's progress file).
    pub seen: bool,
    /// The menu it is in. Used for progress, not sent.
    #[serde(skip)]
    menu: MenuRef,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct MenuRef {
    /// The texts of all its choices.
    choices: Vec<String>,
    /// The choice has an `if`, so it isn't always on offer.
    conditional: bool,
    /// Its statement in the compiled script, or those of all menus it could be.
    ids: Vec<StatementId>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RouteMap {
    /// `selector`, `endings` or `linear`.
    pub shape: String,
    pub routes: Vec<ProposedRoute>,
    pub decisions: Vec<ProposedDecision>,
    pub notes: Vec<String>,
    pub stats: RouteMapStats,
    /// Scene names per route key, and the route's last scenes. Used for progress, not sent.
    #[serde(skip)]
    pub route_scenes: HashMap<String, (Vec<String>, Vec<String>)>,
    /// The names of all scenes in the scripts. Used for progress, not sent.
    #[serde(skip)]
    pub scenes: Vec<String>,
    /// Whether the game's progress file was found, so `seen_labels` / `finished` mean something.
    pub progress_found: bool,
    /// Scenes the reader has seen in this game, over all routes.
    pub seen_total: u32,
    /// Choices in scenes the reader has seen that they may or may not have been offered.
    pub unclear_choices: u32,
    /// Every label key from the progress file (not limited to mapped route scenes).
    /// Art Shelf soft-unlock matches folders/titles against these.
    #[serde(default)]
    pub seen_keys: Vec<String>,
}

/// Map the routes of the game at `game_path`, with progress from its `persistent` file when
/// there is one. `None` when no readable script exists at all.
pub fn map_routes(ctx: &crate::cores::SaveCtx<'_>, cast: &[CastMember]) -> Option<RouteMap> {
    let base = cached_map(ctx.game_path, cast)?;
    let seen = super::progress::seen_labels(ctx);
    let history = if seen.is_some() { ReadDialogue::load(ctx) } else { ReadDialogue::default() };
    Some(apply_progress(base, seen.as_ref(), &history))
}

/// The map for a game's scripts, worked out once and reused until a script file changes.
/// Large compiled games take seconds to read; the Routes tab asks every time it opens.
fn cached_map(game_path: &Path, cast: &[CastMember]) -> Option<RouteMap> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (u64, RouteMap)>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = game_path.to_path_buf();
    let stamp = scripts_fingerprint(game_path, cast);
    if let Some((s, map)) = cache.lock().ok()?.get(&key) {
        if *s == stamp {
            return Some(map.clone());
        }
    }
    let (scripts, menus) = read_story_scripts_and_menus(game_path);
    let mut map = map_from_sources(&scripts, cast)?;
    for d in &mut map.decisions {
        d.menu.ids = matching_menus(&menus, &d.label, &d.menu.choices);
    }
    if let Ok(mut c) = cache.lock() {
        c.insert(key, (stamp, map.clone()));
    }
    Some(map)
}

/// Changes whenever a script, compiled script or archive is added, removed or edited, or the
/// cast VNCove matches names against changes.
fn scripts_fingerprint(game_path: &Path, cast: &[CastMember]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    let files = crate::game_files::GameFiles::title(game_path);
    for root in super::title::renpy_game_roots(game_path).into_iter().chain(std::iter::once(game_path.to_path_buf())) {
        for entry in files.walk(&root).into_iter().flat_map(|walk| walk.max_depth(7)).filter_map(|e| e.ok()) {
            let ext = entry.path().extension().and_then(|e| e.to_str()).unwrap_or("");
            if !matches!(ext, "rpy" | "rpyc" | "rpa") {
                continue;
            }
            entry.path().hash(&mut h);
            if let Ok(meta) = entry.metadata() {
                meta.len().hash(&mut h);
                meta.modified().ok().hash(&mut h);
            }
        }
    }
    for m in cast {
        (&m.id, &m.name, &m.var, &m.role).hash(&mut h);
    }
    h.finish()
}

/// More menus than this with the same choices can't be told apart.
const MAX_SAME_MENUS: usize = 100;

/// The compiled menus with these choices: those in the same scene, or else all of them.
fn matching_menus(menus: &CompiledMenus, label: &str, choices: &[String]) -> Vec<StatementId> {
    let key: Vec<String> = choices.iter().map(|c| choice_key(c)).collect();
    let Some(same) = menus.get(&key).filter(|same| same.len() <= MAX_SAME_MENUS) else { return Vec::new() };
    let here = same.values().any(|scene| scene == label);
    same.iter().filter(|(_, scene)| !here || *scene == label).map(|(id, _)| id.clone()).collect()
}

fn apply_progress(mut map: RouteMap, seen: Option<&SeenLabels>, history: &ReadDialogue) -> RouteMap {
    let scenes = std::mem::take(&mut map.route_scenes);
    let Some(seen) = seen else {
        map.notes.push("No progress file was found for this game yet, so nothing is marked as reached.".into());
        return map;
    };
    map.progress_found = true;
    map.seen_keys = seen.names(&map.scenes).into_iter().map(String::from).collect();
    for d in &mut map.decisions {
        // Starting a scene doesn't mean that the reader has got to every menu in it. Of menus
        // that look the same, all have to be answered.
        let MenuRef { conditional, ids, .. } = &d.menu;
        let answered = !ids.is_empty() && ids.iter().all(|id| history.has_seen(id));
        d.seen = answered && (!conditional || ids.iter().all(|id| history.has_chosen(id, &d.choice_text)));
        if !d.seen && (answered || (ids.is_empty() && seen.contains(&d.label))) {
            map.unclear_choices += 1;
        }
    }
    for route in &mut map.routes {
        if let Some((labels, last)) = scenes.get(&route.key) {
            route.seen_labels = labels.iter().filter(|l| seen.contains(l)).count() as u32;
            route.finished = last.iter().any(|l| seen.contains(l));
        }
    }
    map.seen_total = scenes.values().flat_map(|(l, _)| l.iter()).filter(|l| seen.contains(l)).collect::<HashSet<_>>().len() as u32;
    map.notes.push(if map.seen_total == 0 {
        "VNCove read the game’s progress file: you haven’t reached any of these scenes yet.".into()
    } else {
        format!("VNCove read the game’s progress file: you’ve seen {} of these scenes.", map.seen_total)
    });
    map
}

/// "Day 12" or "Chapter 3" from a scene name such as `Day12_Pellam`, `d22vale` or
/// `cap1_day2_path1`. Empty when the name carries no such marker.
pub fn scene_group(label: &str) -> String {
    let words: Vec<String> = humanize(label).to_lowercase().split(' ').map(str::to_string).collect();
    let number_after = |i: usize| words.get(i + 1).filter(|w| w.chars().all(|c| c.is_ascii_digit()) && !w.is_empty());
    for (i, w) in words.iter().enumerate() {
        if matches!(w.as_str(), "day" | "d") {
            if let Some(n) = number_after(i) {
                return format!("Day {}", plain_number(n));
            }
        }
    }
    for (i, w) in words.iter().enumerate() {
        let kind = match w.as_str() {
            "chapter" | "ch" | "chap" | "cap" => "Chapter",
            "act" => "Act",
            "episode" | "ep" => "Episode",
            "part" => "Part",
            "week" => "Week",
            _ => continue,
        };
        if let Some(n) = number_after(i) {
            return format!("{kind} {}", plain_number(n));
        }
    }
    String::new()
}

/// "07" -> "7", "0" -> "0".
fn plain_number(n: &str) -> &str {
    let t = n.trim_start_matches('0');
    if t.is_empty() { "0" } else { t }
}

/// Map routes from already-loaded script sources. Identical files (a game folder and its
/// `.app` bundle often carry the same scripts) are read once.
pub fn map_from_sources(scripts: &[String], cast: &[CastMember]) -> Option<RouteMap> {
    let mut an = Analyzer::default();
    let mut seen: HashSet<u64> = HashSet::new();
    let mut files = 0u32;
    for content in scripts {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        content.hash(&mut h);
        if !seen.insert(h.finish()) {
            continue;
        }
        let tree = build_tree(content);
        let before = an.labels.len();
        an.file(&tree);
        if an.labels.len() > before {
            files += 1;
        }
    }
    if an.labels.is_empty() {
        return None;
    }
    Some(an.finish(files, cast))
}

// ---------------------------------------------------------------------------
// Lines -> indentation tree
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Node {
    text: String,
    children: Vec<Node>,
}

/// Drop a trailing `# comment` (outside strings) and report the bracket depth change and
/// whether the line leaves a triple-quoted string open.
fn scan_line(line: &str) -> (String, i32, Option<&'static str>) {
    let bytes = line.as_bytes();
    let mut depth = 0i32;
    let mut i = 0usize;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'#' => return (line[..i].trim_end().to_string(), depth, None),
            b'"' | b'\'' => {
                let triple: &'static str = if c == b'"' { "\"\"\"" } else { "'''" };
                if line[i..].starts_with(triple) {
                    match line[i + 3..].find(triple) {
                        Some(end) => i += 3 + end + 3,
                        None => return (line.trim_end().to_string(), depth, Some(triple)),
                    }
                    continue;
                }
                i += 1;
                while i < bytes.len() && bytes[i] != c {
                    if bytes[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b')' | b']' | b'}' => {
                depth -= 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    (line.trim_end().to_string(), depth, None)
}

fn build_tree(src: &str) -> Vec<Node> {
    // Logical lines: (indent, text). Bracket continuations are folded into one line and the
    // inside of multi-line triple-quoted strings is dropped.
    let mut lines: Vec<(usize, String)> = Vec::new();
    let mut open_triple: Option<&'static str> = None;
    let mut depth = 0i32;
    for raw in src.lines() {
        if let Some(delim) = open_triple {
            if raw.contains(delim) {
                open_triple = None;
            }
            continue;
        }
        let trimmed = raw.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.len() - trimmed.len();
        let (text, delta, triple) = scan_line(trimmed);
        open_triple = triple;
        if text.is_empty() {
            continue;
        }
        if depth > 0 {
            if let Some(last) = lines.last_mut() {
                last.1.push(' ');
                last.1.push_str(&text);
            }
        } else {
            lines.push((indent, text));
        }
        depth = (depth + delta).max(0);
    }

    fn parse(lines: &[(usize, String)], pos: &mut usize, indent: usize) -> Vec<Node> {
        let mut out: Vec<Node> = Vec::new();
        while *pos < lines.len() {
            let (ind, text) = &lines[*pos];
            if *ind < indent {
                break;
            }
            *pos += 1;
            let children = match lines.get(*pos) {
                Some((next, _)) if *next > *ind => parse(lines, pos, *next),
                _ => Vec::new(),
            };
            out.push(Node { text: text.clone(), children });
        }
        out
    }
    let mut pos = 0usize;
    // Start at indent 0 so a file whose first line is indented deeper than later ones still parses.
    parse(&lines, &mut pos, 0)
}

// ---------------------------------------------------------------------------
// Small parsers
// ---------------------------------------------------------------------------

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// First word of a statement and the rest. `$` is its own word.
fn split_first(text: &str) -> (&str, &str) {
    if let Some(rest) = text.strip_prefix('$') {
        return ("$", rest.trim_start());
    }
    let end = text.find(|c: char| !is_ident_char(c)).unwrap_or(text.len());
    (&text[..end], text[end..].trim_start())
}

/// Read a quoted string at the start of `s`. Returns the contents and what follows.
fn read_quoted(s: &str) -> Option<(String, &str)> {
    let mut chars = s.char_indices();
    let (_, q) = chars.next()?;
    if q != '"' && q != '\'' {
        return None;
    }
    let mut out = String::new();
    let mut escaped = false;
    for (i, c) in chars {
        if escaped {
            out.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == q {
            return Some((out, &s[i + c.len_utf8()..]));
        } else {
            out.push(c);
        }
    }
    None
}

/// `label name:` / `label name(args):` -> name.
fn parse_label(rest: &str) -> Option<String> {
    let rest = rest.trim();
    let body = rest.strip_suffix(':')?.trim_end();
    let end = body.find(|c: char| !(is_ident_char(c) || c == '.')).unwrap_or(body.len());
    let name = &body[..end];
    let tail = body[end..].trim();
    // `label _("Text"):` is a screen widget, not a script label.
    if name.is_empty() || name == "_" || !(tail.is_empty() || tail.starts_with('(')) {
        return None;
    }
    Some(name.to_string())
}

/// Target of `jump x` / `call x(args) from y`. `None` for `expression` and `screen` forms.
fn parse_target(rest: &str) -> Option<String> {
    let rest = rest.trim();
    let end = rest.find(|c: char| !(is_ident_char(c) || c == '.')).unwrap_or(rest.len());
    let name = &rest[..end];
    if name.is_empty() || name == "expression" || name == "screen" {
        return None;
    }
    Some(name.to_string())
}

/// Label named in `renpy.jump("x")`, `Jump("x")`, `Start("x")`, `renpy.call("x")`, `Call("x")`.
fn python_targets(text: &str) -> Vec<(bool, String)> {
    const FORMS: &[(&str, bool)] = &[
        ("renpy.jump(", true),
        ("renpy.call(", false),
        ("Jump(", true),
        ("Start(", true),
        ("Call(", false),
    ];
    let mut out = Vec::new();
    for (form, is_jump) in FORMS {
        let mut from = 0usize;
        while let Some(pos) = text[from..].find(form) {
            let at = from + pos;
            from = at + form.len();
            // `Jump(` must not be the tail of a longer name such as `renpy.jump(` / `MyJump(`.
            if at > 0 {
                let prev = text[..at].chars().next_back().unwrap_or(' ');
                if is_ident_char(prev) || (prev == '.' && !form.starts_with("renpy.")) {
                    continue;
                }
            }
            if let Some((name, _)) = read_quoted(text[from..].trim_start()) {
                if !name.is_empty() && name.chars().all(|c| is_ident_char(c) || c == '.') {
                    out.push((*is_jump, name));
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
enum Op {
    Set,
    Add,
    Sub,
}

#[derive(Debug, Clone, PartialEq)]
struct Assign {
    var: String,
    op: Op,
    value: String,
}

/// `var = value`, `var += n`, `var -= n` from a `$` line.
fn parse_assign(code: &str) -> Option<Assign> {
    let code = code.trim();
    let end = code.find(|c: char| !(is_ident_char(c) || c == '.')).unwrap_or(code.len());
    let var = &code[..end];
    if var.is_empty() || var.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    let rest = code[end..].trim_start();
    let (op, value) = if let Some(v) = rest.strip_prefix("+=") {
        (Op::Add, v)
    } else if let Some(v) = rest.strip_prefix("-=") {
        (Op::Sub, v)
    } else if rest.starts_with("==") {
        return None;
    } else {
        (Op::Set, rest.strip_prefix('=')?)
    };
    let value = value.trim();
    if value.is_empty() {
        return None;
    }
    Some(Assign { var: var.to_string(), op, value: value.to_string() })
}

/// A value a route selector can hold: an identifier path (`Route.Doc`) or a quoted string.
fn selector_value(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if let Some((s, tail)) = read_quoted(raw) {
        return (tail.trim().is_empty() && !s.is_empty() && s.len() <= 40).then_some(s);
    }
    if raw.is_empty() || !raw.chars().all(|c| is_ident_char(c) || c == '.') {
        return None;
    }
    if raw.chars().next().is_some_and(|c| c.is_ascii_digit()) || matches!(raw, "True" | "False" | "None") {
        return None;
    }
    Some(raw.to_string())
}

enum CondAtom {
    /// `var is value` / `var == value`
    Eq(String, String),
    /// `var >= n` and friends: a points check.
    Threshold(String),
}

/// Break an `if` condition into the simple atoms we understand. A condition with `or` is
/// not narrowed to any one value, so it yields nothing.
fn parse_cond(cond: &str) -> Vec<CondAtom> {
    let mut out = Vec::new();
    if cond.contains(" or ") {
        return out;
    }
    for part in cond.split(" and ") {
        let part = part.trim().trim_matches(|c| c == '(' || c == ')').trim();
        let end = part.find(|c: char| !(is_ident_char(c) || c == '.')).unwrap_or(part.len());
        let var = &part[..end];
        if var.is_empty() || var == "not" {
            continue;
        }
        let rest = part[end..].trim_start();
        if rest.starts_with("is not") || rest.starts_with("!=") {
            continue;
        }
        if let Some(v) = rest.strip_prefix("is ").or_else(|| rest.strip_prefix("==")) {
            if let Some(value) = selector_value(v) {
                out.push(CondAtom::Eq(var.to_string(), value));
            }
        } else if rest.starts_with(">=") || rest.starts_with('>') || rest.starts_with("<=") || rest.starts_with('<') {
            out.push(CondAtom::Threshold(var.to_string()));
        }
    }
    out
}

/// Statements that are never a line of dialogue, even with a quoted string on the line.
const NOT_SAY: &[&str] = &[
    "label", "menu", "if", "elif", "else", "while", "for", "jump", "call", "return", "pass", "scene", "show",
    "hide", "with", "window", "camera", "play", "stop", "queue", "voice", "pause", "define", "default", "init",
    "python", "image", "transform", "screen", "style", "translate", "layeredimage", "testcase", "rpy", "old",
    "new", "set", "at", "onlayer", "zorder", "behind", "as", "use", "renpy", "nvl", "import", "from", "extend",
];

/// Statements whose block holds no story flow.
const SKIP_BLOCK: &[&str] = &[
    "python", "init", "screen", "style", "transform", "image", "layeredimage", "translate", "testcase", "show",
    "scene", "hide", "camera", "define", "default", "window", "with", "nvl",
];

/// `speaker "text"` -> (Some(speaker), text); `"text"` -> (None, text).
fn parse_say(text: &str) -> Option<(Option<String>, String)> {
    if let Some((s, tail)) = read_quoted(text) {
        let tail = tail.trim();
        // `"Name" "text"` uses a literal name as the speaker.
        if let Some((second, _)) = read_quoted(tail) {
            return Some((None, second));
        }
        return (tail.is_empty() || tail.starts_with("with ") || tail.starts_with('(')).then_some((None, s));
    }
    let (first, rest) = split_first(text);
    if first.is_empty() || NOT_SAY.contains(&first) {
        return None;
    }
    let quote = rest.find(['"', '\''])?;
    if !rest[..quote].chars().all(|c| is_ident_char(c) || c.is_whitespace() || c == '@' || c == '-') {
        return None;
    }
    let (s, _) = read_quoted(&rest[quote..])?;
    Some((Some(first.to_string()), s))
}

// ---------------------------------------------------------------------------
// Flow analysis
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct LabelInfo {
    name: String,
    /// Jump target and the `var is value` conditions it sits under.
    jumps: Vec<(String, Vec<(String, String)>)>,
    calls: Vec<String>,
    falls_to: Option<String>,
    has_return: bool,
    speakers: HashMap<String, u32>,
    words: u64,
    /// `$` assignments at the very top of the label, before anything happens. A choice that
    /// jumps here gets these effects (`label path2:` / `$ vandrel_love += 1`).
    lead_assigns: Vec<Assign>,
    lead_done: bool,
}

#[derive(Debug, Default)]
struct ChoiceInfo {
    text: String,
    conditional: bool,
    jumps: Vec<String>,
    assigns: Vec<Assign>,
}

#[derive(Debug, Default)]
struct MenuInfo {
    label: String,
    prompt: Option<String>,
    choices: Vec<ChoiceInfo>,
}

#[derive(Default)]
struct Analyzer {
    labels: Vec<LabelInfo>,
    by_name: HashMap<String, usize>,
    menus: Vec<MenuInfo>,
    /// var -> value -> how many conditions test it.
    cond_uses: HashMap<String, BTreeMap<String, u32>>,
    /// (var, value, jump target) for jumps guarded by `var is value`.
    cond_jumps: Vec<(String, String, String)>,
    /// (var, value, called label, calling label) for calls guarded by `var is value`.
    cond_calls: Vec<(String, String, String, usize)>,
    thresholds: HashMap<String, u32>,
    /// Words spoken inside `if var is value:` blocks, per (label, var, value).
    cond_words: HashMap<(usize, String, String), u64>,
    /// Every variable any condition reads: a choice that sets one changes something later.
    tested: HashSet<String>,

    cur: Option<usize>,
    global: String,
    conds: Vec<(String, String)>,
    choice: Option<(usize, usize)>,
}

impl Analyzer {
    fn file(&mut self, nodes: &[Node]) {
        self.cur = None;
        self.conds.clear();
        self.choice = None;
        // The whole file is one block. Ren'Py does not require a label's body to be
        // indented, so statements at the label's own level still belong to it, and a label
        // that runs off its end falls into the next one.
        self.block(nodes);
    }

    fn start_label(&mut self, raw: &str) -> usize {
        let name = match raw.strip_prefix('.') {
            Some(local) => format!("{}.{}", self.global, local),
            None => {
                self.global = raw.to_string();
                raw.to_string()
            }
        };
        let idx = match self.by_name.get(&name) {
            Some(i) => *i,
            None => {
                self.labels.push(LabelInfo { name: name.clone(), ..Default::default() });
                self.by_name.insert(name, self.labels.len() - 1);
                self.labels.len() - 1
            }
        };
        self.cur = Some(idx);
        idx
    }

    fn resolve(&self, target: &str) -> String {
        match target.strip_prefix('.') {
            Some(local) => format!("{}.{}", self.global, local),
            None => target.to_string(),
        }
    }

    fn add_jump(&mut self, target: &str) {
        let target = self.resolve(target);
        if let Some(c) = self.cur {
            self.labels[c].jumps.push((target.clone(), self.conds.clone()));
        }
        if let Some((m, c)) = self.choice {
            self.menus[m].choices[c].jumps.push(target.clone());
        }
        for (var, value) in &self.conds {
            self.cond_jumps.push((var.clone(), value.clone(), target.clone()));
        }
    }

    fn add_call(&mut self, target: &str) {
        let target = self.resolve(target);
        if let Some(c) = self.cur {
            for (var, value) in &self.conds {
                self.cond_calls.push((var.clone(), value.clone(), target.clone(), c));
            }
            self.labels[c].calls.push(target);
        }
    }

    fn mark_return(&mut self) {
        if let Some(c) = self.cur {
            self.labels[c].has_return = true;
        }
    }

    /// Analyse a block. Returns true when control cannot run off its end.
    fn block(&mut self, nodes: &[Node]) -> bool {
        let mut terminal = false;
        let mut i = 0usize;
        while i < nodes.len() {
            let node = &nodes[i];
            let (kw, rest) = split_first(&node.text);
            // Past a jump or return only a nested label can be reached.
            if terminal && kw != "label" {
                i += 1;
                continue;
            }
            match kw {
                "label" => {
                    if let Some(name) = parse_label(rest) {
                        let prev = self.cur;
                        let idx = self.start_label(&name);
                        if let (Some(p), false) = (prev, terminal) {
                            if p != idx {
                                self.labels[p].falls_to = Some(self.labels[idx].name.clone());
                            }
                        }
                        terminal = self.block(&node.children);
                    }
                }
                "jump" => {
                    self.end_lead();
                    if let Some(t) = parse_target(rest) {
                        self.add_jump(&t);
                    }
                    terminal = true;
                }
                "return" => {
                    self.mark_return();
                    terminal = true;
                }
                "call" => {
                    self.end_lead();
                    if let Some(t) = parse_target(rest) {
                        self.add_call(&t);
                    }
                }
                "menu" => {
                    self.end_lead();
                    terminal = self.menu(node);
                }
                "if" => {
                    self.end_lead();
                    let mut all_terminal = true;
                    let mut has_else = false;
                    // The one variable every branch tests, when that is how the chain reads.
                    let mut chain_var: Option<String> = None;
                    let mut same_var = true;
                    let mut branches = 0usize;
                    let mut j = i;
                    while j < nodes.len() {
                        let (k, r) = split_first(&nodes[j].text);
                        if j > i && k != "elif" && k != "else" {
                            break;
                        }
                        let pushed = if k == "else" {
                            has_else = true;
                            0
                        } else {
                            let before = self.conds.len();
                            let pushed = self.push_cond(r.trim_end_matches(':'));
                            let var = (pushed == 1).then(|| self.conds[before].0.clone());
                            same_var &= var.is_some() && (chain_var.is_none() || chain_var == var);
                            chain_var = chain_var.or(var);
                            branches += 1;
                            pushed
                        };
                        all_terminal &= self.block(&nodes[j].children);
                        self.conds.truncate(self.conds.len() - pushed);
                        j += 1;
                    }
                    // `if route is A: jump a / elif route is B: jump b` has no `else`, but it
                    // covers the routes: nothing runs off the end of a dispatch like that.
                    let dispatch = same_var && branches >= 2;
                    terminal = all_terminal && (has_else || dispatch);
                    i = j;
                    continue;
                }
                "while" | "for" => {
                    self.block(&node.children);
                }
                "$" => {
                    for (is_jump, target) in python_targets(rest) {
                        if is_jump {
                            self.add_jump(&target);
                            terminal = true;
                        } else {
                            self.add_call(&target);
                        }
                    }
                    if rest.contains("renpy.full_restart(") || rest.contains("MainMenu(") {
                        self.mark_return();
                        terminal = true;
                    }
                    if let Some(a) = parse_assign(rest) {
                        match (self.choice, self.cur) {
                            (Some((m, c)), _) => self.menus[m].choices[c].assigns.push(a),
                            (None, Some(c)) if !self.labels[c].lead_done && self.conds.is_empty() => {
                                self.labels[c].lead_assigns.push(a)
                            }
                            _ => {}
                        }
                    }
                }
                _ if SKIP_BLOCK.contains(&kw) => {}
                _ => {
                    if let (Some(c), Some((speaker, text))) = (self.cur, parse_say(&node.text)) {
                        self.labels[c].lead_done = true;
                        let words = count_words(&text);
                        self.labels[c].words += words;
                        for (var, value) in &self.conds {
                            *self.cond_words.entry((c, var.clone(), value.clone())).or_insert(0) += words;
                        }
                        if let Some(s) = speaker {
                            *self.labels[c].speakers.entry(s).or_insert(0) += 1;
                        }
                    }
                }
            }
            i += 1;
        }
        terminal
    }

    fn end_lead(&mut self) {
        if let Some(c) = self.cur {
            self.labels[c].lead_done = true;
        }
    }

    /// Record what a condition tests and push the values it narrows to. Returns how many
    /// were pushed so the caller can pop them.
    fn push_cond(&mut self, cond: &str) -> usize {
        for word in cond.split(|c: char| !(is_ident_char(c) || c == '.')) {
            if word.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
                && !matches!(word, "not" | "and" | "or" | "is" | "in" | "True" | "False" | "None")
            {
                self.tested.insert(word.to_string());
            }
        }
        let mut pushed = 0;
        for atom in parse_cond(cond) {
            match atom {
                CondAtom::Eq(var, value) => {
                    *self.cond_uses.entry(var.clone()).or_default().entry(value.clone()).or_insert(0) += 1;
                    self.conds.push((var, value));
                    pushed += 1;
                }
                CondAtom::Threshold(var) => *self.thresholds.entry(var).or_insert(0) += 1,
            }
        }
        pushed
    }

    fn menu(&mut self, node: &Node) -> bool {
        let label = self.cur.map(|c| self.labels[c].name.clone()).unwrap_or_default();
        let m = self.menus.len();
        self.menus.push(MenuInfo { label, ..Default::default() });
        let outer = self.choice;
        let mut all_terminal = true;
        for child in &node.children {
            let Some((text, tail)) = read_quoted(&child.text) else {
                // `speaker "question"` caption.
                if let Some((_, said)) = parse_say(&child.text) {
                    self.menus[m].prompt = Some(said);
                }
                continue;
            };
            let tail = tail.trim();
            if !tail.ends_with(':') {
                // A caption: `"question"` or `"" "question"`.
                let caption = read_quoted(tail).map(|(s, _)| s).unwrap_or(text);
                if !caption.trim().is_empty() {
                    self.menus[m].prompt = Some(caption);
                }
                continue;
            }
            let c = self.menus[m].choices.len();
            let conditional = tail.trim_end_matches(':').split_whitespace().any(|word| word == "if");
            self.menus[m].choices.push(ChoiceInfo { text, conditional, ..Default::default() });
            self.choice = Some((m, c));
            all_terminal &= self.block(&child.children);
        }
        self.choice = outer;
        !self.menus[m].choices.is_empty() && all_terminal
    }
}

// ---------------------------------------------------------------------------
// Graph -> proposal
// ---------------------------------------------------------------------------

/// Split `outsideLighthouseSuccess` / `End_screen1` into words.
fn humanize(label: &str) -> String {
    let mut out = String::new();
    let mut prev: Option<char> = None;
    for c in label.chars() {
        if c == '_' || c == '.' {
            if !out.ends_with(' ') {
                out.push(' ');
            }
            prev = None;
            continue;
        }
        if let Some(p) = prev {
            if (c.is_uppercase() && p.is_lowercase()) || (c.is_ascii_digit() != p.is_ascii_digit()) {
                out.push(' ');
            }
        }
        out.extend(c.to_lowercase());
        prev = Some(c);
    }
    let out = out.trim().to_string();
    let mut chars = out.chars();
    match chars.next() {
        Some(f) => f.to_uppercase().collect::<String>() + chars.as_str(),
        None => out,
    }
}

fn ending_kind(name: &str) -> &'static str {
    let lower = humanize(name).to_lowercase();
    let has = |words: &[&str]| lower.split(' ').any(|w| words.contains(&w));
    let bad = has(&["bad", "sad", "fail", "failure", "failed", "death", "dead", "gameover", "lose", "lost"]);
    // `neutral_bad_ending` is one scene that plays out either way depending on a flag: calling
    // it "bad" would be wrong half the time, so the name carries it instead of a kind.
    if bad && has(&["normal", "neutral", "good", "happy"]) {
        "other"
    } else if bad {
        "bad"
    } else if has(&["true"]) {
        "true"
    } else if has(&["good", "happy", "success", "win", "best"]) {
        "good"
    } else if has(&["normal", "neutral"]) {
        "normal"
    } else {
        "other"
    }
}

fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Find the cast member a route value, choice or variable name refers to.
fn match_cast<'a>(cast: &'a [CastMember], candidates: &[&str]) -> Option<&'a CastMember> {
    for cand in candidates {
        // `Route.Doc` -> `Doc`.
        let key = norm(cand.rsplit('.').next().unwrap_or(cand));
        if key.len() < 2 {
            continue;
        }
        let hit = cast.iter().find(|m| {
            m.role != "protagonist"
                && (norm(&m.name) == key
                    || m.name.split_whitespace().next().map(norm).is_some_and(|f| f == key && f.len() >= 3)
                    || m.aliases.iter().any(|a| norm(a) == key)
                    || m.var.as_deref().map(norm).is_some_and(|v| v == key && v.len() >= 3))
        });
        if hit.is_some() {
            return hit;
        }
    }
    None
}

/// Cast member whose name is embedded in a points variable such as `vandrel_love`.
fn cast_in_var<'a>(cast: &'a [CastMember], var: &str) -> Option<&'a CastMember> {
    let parts: Vec<String> = var.split(['_', '.']).map(norm).filter(|p| p.len() >= 3).collect();
    let exact = cast.iter().find(|m| {
        m.role != "protagonist"
            && parts.iter().any(|p| {
                m.name.split_whitespace().next().map(norm).is_some_and(|f| &f == p)
                    || m.var.as_deref().map(norm).is_some_and(|v| &v == p)
            })
    });
    if exact.is_some() {
        return exact;
    }
    // Run-together names: `vandrlike`, `doridislike`, `VandrelLove`. Take what is left
    // once the measure is cut off, and match it to the start of a first name.
    let lower = var.rsplit('.').next().unwrap_or(var).to_lowercase().replace('_', "");
    let stem = POINT_SUFFIXES.iter().find_map(|s| lower.strip_suffix(s)).unwrap_or(&lower);
    if stem.len() < 4 {
        return None;
    }
    cast.iter().find(|m| {
        m.role != "protagonist" && m.name.split_whitespace().next().map(norm).is_some_and(|f| f.starts_with(stem))
    })
}

/// Endings of run-together points variables, longest first so `dislike` wins over `like`.
const POINT_SUFFIXES: &[&str] = &[
    "affection", "relationship", "romance", "distrust", "dislike", "jealous", "points", "hearts", "trust", "love", "like",
    "aff", "pts", "rel",
];

/// A counter that measures how a relationship or the story is going (`vandrel_love`,
/// `vandrlike`, `score`), as opposed to bookkeeping such as `pel_counter_3` or `money`.
fn is_measure(var: &str) -> bool {
    let v = var.rsplit('.').next().unwrap_or(var).to_lowercase();
    is_negative_measure(&v)
        || POINT_SUFFIXES.iter().any(|s| v.contains(s))
        || ["score", "karma", "points", "affinity", "favor", "favour", "corruption", "courage", "morality"]
            .iter()
            .any(|w| v.contains(w))
}

/// Points that measure how much someone *dislikes* you: raising them is a bad sign.
fn is_negative_measure(var: &str) -> bool {
    let v = var.to_lowercase();
    ["dislike", "hate", "distrust", "jealous", "anger", "angry", "annoy", "suspicion", "rage"].iter().any(|w| v.contains(w))
}

const LATER: &str = "Changes something later in the story";

/// What a points variable measures, for plain-language outcomes (`vandrel_love` -> "affection").
fn points_word(var: &str) -> &'static str {
    let v = var.to_lowercase();
    if is_negative_measure(&v) {
        return if v.contains("jealous") { "jealousy" } else if v.contains("distrust") { "distrust" } else { "dislike" };
    }
    if ["love", "aff", "affection", "like", "heart", "romance", "rel", "relationship", "bond", "trust"]
        .iter()
        .any(|w| v.split(['_', '.']).any(|p| p == *w || p.starts_with(w) || p.ends_with(w)))
    {
        "affection"
    } else {
        "points"
    }
}

/// "osric_love" -> "Osric’s affection" when the cast is unknown; otherwise the variable in words.
fn points_subject(var: &str) -> String {
    const MEASURES: &[&str] = &["love", "aff", "affection", "like", "likes", "heart", "hearts", "romance", "rel",
        "relationship", "bond", "trust", "points", "pts", "score", "lp", "rp", "ap"];
    let short = var.rsplit('.').next().unwrap_or(var);
    if !short.contains('_') {
        // `pellamlike` -> "Pellam’s affection", `doridislike` -> "Dori’s dislike".
        // Only ASCII, so that a length in one is the same length in the other.
        let lower = short.to_ascii_lowercase();
        if let Some(stem) = POINT_SUFFIXES.iter().find_map(|s| lower.strip_suffix(s)).filter(|s| s.len() >= 3) {
            let name: String = short[..stem.len()].to_string();
            let mut c = name.chars();
            let title = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
            return format!("{title}’s {}", points_word(var));
        }
    }
    let parts: Vec<&str> = short.split('_').filter(|p| !p.is_empty()).collect();
    let name: Vec<&str> = parts.iter().copied().filter(|p| !MEASURES.contains(&p.to_lowercase().as_str())).collect();
    if name.len() == 1 && name.len() < parts.len() && name[0].chars().all(char::is_alphabetic) {
        let mut chars = name[0].chars();
        let title: String = chars.next().map(|f| f.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default();
        return format!("{title}’s {}", points_word(var));
    }
    humanize(var).to_lowercase()
}

/// Variables that track a battle or minigame, not the story's branch.
const MINIGAME_WORDS: &[&str] = &[
    "enemy", "enemies", "monster", "opponent", "foe", "target", "turn", "attack", "battle", "combat", "weapon", "spell",
    "card", "dice", "minigame",
];

const ROUTE_WORDS: &[&str] = &["route", "path", "branch", "arc", "heroine", "partner", "roommate", "loveinterest"];

struct Selector {
    var: String,
    /// value -> the menu choice text that sets it, in menu order.
    values: Vec<(String, Option<String>)>,
    prompt: Option<String>,
    uses: u32,
}

impl Analyzer {
    /// Labels control can move to from `i`. With `only`, jumps guarded by a different
    /// value of that variable are not taken: the graph as one route sees it.
    fn successors(&self, i: usize, calls: bool, only: Option<(&str, &str)>) -> Vec<usize> {
        let l = &self.labels[i];
        let mut out: Vec<usize> = Vec::new();
        for (target, guards) in &l.jumps {
            if let Some((var, value)) = only {
                if guards.iter().any(|(gv, gval)| gv == var && gval != value) {
                    continue;
                }
            }
            if let Some(t) = self.by_name.get(target) {
                out.push(*t);
            }
        }
        if let Some(t) = l.falls_to.as_ref().and_then(|n| self.by_name.get(n)) {
            out.push(*t);
        }
        if calls {
            out.extend(l.calls.iter().filter_map(|n| self.by_name.get(n)).copied());
        }
        out
    }

    fn reach(&self, seeds: &[usize], calls: bool) -> HashSet<usize> {
        self.reach_as(seeds, calls, None)
    }

    fn reach_as(&self, seeds: &[usize], calls: bool, only: Option<(&str, &str)>) -> HashSet<usize> {
        let mut seen: HashSet<usize> = seeds.iter().copied().collect();
        let mut queue: VecDeque<usize> = seeds.iter().copied().collect();
        while let Some(i) = queue.pop_front() {
            for s in self.successors(i, calls, only) {
                if seen.insert(s) {
                    queue.push_back(s);
                }
            }
        }
        seen
    }

    /// Variables that pick a route: set to different constants by the choices of one menu
    /// (or tested against several constants), and naming cast members or called "route".
    fn selectors(&self, cast: &[CastMember]) -> Vec<Selector> {
        let mut found: HashMap<String, Selector> = HashMap::new();
        for menu in &self.menus {
            let mut per_var: HashMap<&str, Vec<(String, Option<String>)>> = HashMap::new();
            for choice in &menu.choices {
                for a in &choice.assigns {
                    if a.op != Op::Set {
                        continue;
                    }
                    if let Some(value) = selector_value(&a.value) {
                        let list = per_var.entry(a.var.as_str()).or_default();
                        if !list.iter().any(|(v, _)| *v == value) {
                            list.push((value, Some(choice.text.clone())));
                        }
                    }
                }
            }
            for (var, values) in per_var {
                if values.len() < 2 {
                    continue;
                }
                // The same variable can be set by several menus (one per route, say), each
                // offering a different subset of the values.
                let entry = found.entry(var.to_string()).or_insert_with(|| Selector {
                    var: var.to_string(),
                    values: Vec::new(),
                    prompt: menu.prompt.clone(),
                    uses: 0,
                });
                for (value, text) in values {
                    if !entry.values.iter().any(|(v, _)| *v == value) {
                        entry.values.push((value, text));
                    }
                }
            }
        }
        // Selectors set from a screen or Python never appear in a menu: fall back to the
        // conditions alone, with a stricter bar.
        for (var, values) in &self.cond_uses {
            if found.contains_key(var) || self.thresholds.contains_key(var) {
                continue;
            }
            let total: u32 = values.values().sum();
            if (2..=12).contains(&values.len()) && total >= 10 && values.values().all(|n| *n >= 3) {
                found.insert(
                    var.clone(),
                    Selector {
                        var: var.clone(),
                        values: values.keys().map(|v| (v.clone(), None)).collect(),
                        prompt: None,
                        uses: 0,
                    },
                );
            }
        }

        let mut out: Vec<Selector> = found
            .into_values()
            .filter_map(|mut s| {
                const ENGINE: &[&str] = &["persistent.", "renpy.", "config.", "gui.", "preferences.", "_"];
                if ENGINE.iter().any(|p| s.var.starts_with(p)) {
                    return None;
                }
                s.uses = self.cond_uses.get(&s.var).map(|v| v.values().sum()).unwrap_or(0);
                if s.uses < 4 {
                    return None;
                }
                // A "choose your pronouns" variable looks the same structurally, so the
                // values have to be cast members or the variable has to say it is a route.
                // Only the leads count: a minigame's `enemy_name = "Goblin 2"` names bit parts.
                let named = s
                    .values
                    .iter()
                    .filter(|(v, text)| {
                        match_cast(cast, &[v.as_str(), text.as_deref().unwrap_or("")])
                            .is_some_and(|m| m.role == "main" || m.role == "primary")
                    })
                    .count();
                let var_norm = norm(&s.var);
                // Combat and minigame state switches between named things just like a route
                // does, but it is never a route.
                let minigame = MINIGAME_WORDS.iter().any(|w| var_norm.contains(w));
                (!minigame && (named >= 2 || ROUTE_WORDS.iter().any(|w| var_norm.contains(w)))).then_some(s)
            })
            .collect();
        out.sort_by(|a, b| b.uses.cmp(&a.uses).then_with(|| a.var.cmp(&b.var)));
        out
    }

    /// Epilogue and ending scenes named in the script: `epi_vand_1`, `neutral_bad_ending`,
    /// `sad_vandrel_ending`. Day-specific scenes (`ending_d22vand`) and helpers with several
    /// extra words (`epi_show_next_card`) are not endings.
    fn epilogue_routes<'c>(&self, cast: &'c [CastMember]) -> Vec<(usize, String, &'static str, Option<&'c CastMember>)> {
        const KNOWN: &[&str] = &[
            "epi", "epilogue", "ending", "end", "good", "bad", "true", "normal", "neutral", "sad", "happy", "best", "secret", "final",
        ];
        let mut out = Vec::new();
        for (i, l) in self.labels.iter().enumerate() {
            if l.name.starts_with('_') || l.name.contains('.') {
                continue;
            }
            let words: Vec<String> = humanize(&l.name).to_lowercase().split(' ').map(str::to_string).collect();
            let is_epilogue = words.iter().any(|w| w == "epi" || w == "epilogue");
            let is_ending = words.iter().any(|w| w == "ending")
                || words.windows(2).any(|p| p[1] == "end" && ["good", "bad", "true", "normal"].contains(&p[0].as_str()));
            if !(is_epilogue || is_ending) {
                continue;
            }
            // `d22`, `day 3`: a scene that ends one day, not the story.
            let day_marked = words.iter().enumerate().any(|(n, w)| {
                (w.len() > 1 && w.starts_with('d') && w[1..].chars().next().is_some_and(|c| c.is_ascii_digit()))
                    || (w == "day" && words.get(n + 1).is_some_and(|x| x.chars().all(|c| c.is_ascii_digit())))
            });
            if day_marked {
                continue;
            }
            let rest: Vec<&String> = words
                .iter()
                .filter(|w| !KNOWN.contains(&w.as_str()) && !w.chars().all(|c| c.is_ascii_digit()))
                .collect();
            if rest.len() > 1 || (is_epilogue && rest.is_empty()) {
                continue;
            }
            let who = rest.first().map(|w| w.as_str());
            // In a dating game an ending belongs to someone even when its label doesn't say
            // whose (`neutral_bad_ending`): it is whoever does the talking there and in the
            // scenes leading into it.
            let member = who.and_then(|w| match_cast(cast, &[w])).or_else(|| self.ending_owner(i, cast));
            let person = member.map(|m| m.name.clone()).or_else(|| {
                who.map(|w| {
                    let mut c = w.chars();
                    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
                })
            });
            let kind = ending_kind(&l.name);
            let name = match (&person, is_epilogue) {
                (Some(p), true) => format!("{p} route"),
                (Some(p), false) => {
                    let mood: Vec<&str> = words.iter().map(String::as_str).filter(|w| KNOWN.contains(w) && *w != "ending" && *w != "end").collect();
                    format!("{p}: {} ending", if mood.is_empty() { "an".to_string() } else { mood.join(" or ") }).replace(": an ending", " ending")
                }
                (None, _) => humanize(&l.name),
            };
            out.push((i, name, kind, member));
        }
        // One route per epilogue; several numbered parts of one epilogue are one route.
        let mut seen: HashSet<String> = HashSet::new();
        out.retain(|(_, name, _, _)| seen.insert(name.clone()));
        out
    }

    /// The cast member who speaks most in an ending scene and the scenes that lead straight
    /// into it, when they clearly dominate (the protagonist doesn't count).
    fn ending_owner<'c>(&self, label: usize, cast: &'c [CastMember]) -> Option<&'c CastMember> {
        let target = &self.labels[label].name;
        let stem = |v: &str| -> String { v.to_lowercase().chars().take_while(|c| *c != '_' && !c.is_ascii_digit()).collect() };
        let protagonist: HashSet<String> =
            cast.iter().filter(|m| m.role == "protagonist").filter_map(|m| m.var.as_deref().map(stem)).collect();
        let mut lines: HashMap<String, u32> = HashMap::new();
        let leads_here = |l: &LabelInfo| {
            l.jumps.iter().any(|(t, _)| t == target) || l.calls.iter().any(|t| t == target) || l.falls_to.as_deref() == Some(target)
        };
        for (n, l) in self.labels.iter().enumerate() {
            if n != label && !leads_here(l) {
                continue;
            }
            for (speaker, count) in &l.speakers {
                let st = stem(speaker);
                if !st.is_empty() && !protagonist.contains(&st) {
                    *lines.entry(st).or_insert(0) += count;
                }
            }
        }
        let total: u32 = lines.values().sum();
        let (top, count) = lines.into_iter().max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
        if count < 5 || count * 2 < total {
            return None;
        }
        cast.iter().find(|m| m.role != "protagonist" && m.var.as_deref().map(stem).is_some_and(|v| v == top))
    }

    fn finish(self, script_files: u32, cast: &[CastMember]) -> RouteMap {
        let n = self.labels.len();
        let start = self.by_name.get("start").copied();
        let all: Vec<usize> = (0..n).collect();
        // Everything the story can touch, and the part of it that is the main line of
        // control (calls return, so they do not move the main line).
        let story = match start {
            Some(s) => self.reach(&[s], true),
            None => all.iter().copied().collect(),
        };
        // Free-roam games pick the next scene from an on-screen map or schedule, which the
        // script never names. When `start` reaches only a sliver of the scenes, treat every
        // scene as part of the story instead of mapping two labels and giving up.
        let own_labels: HashSet<usize> = all.iter().copied().filter(|i| !self.labels[*i].name.starts_with('_')).collect();
        let free_roam = own_labels.len() >= 40 && story.len() * 5 < own_labels.len();
        let story = if free_roam { own_labels.clone() } else { story };
        let main_flow = match start {
            Some(_) if free_roam => own_labels.clone(),
            Some(s) => self.reach(&[s], false),
            None => all.iter().copied().collect(),
        };
        // A `return` in the main line ends the game; one inside a called label does not.
        let mut endings: Vec<usize> = main_flow.iter().copied().filter(|i| self.labels[*i].has_return).collect();
        endings.sort();

        let mut map = RouteMap {
            scenes: self.labels.iter().map(|l| l.name.clone()).collect(),
            stats: RouteMapStats {
                script_files,
                labels: n as u32,
                story_labels: story.len() as u32,
                endings: endings.len() as u32,
                ..Default::default()
            },
            ..Default::default()
        };

        // Which route each label belongs to exclusively (label index -> route key).
        let mut owner: HashMap<usize, String> = HashMap::new();
        // Every route's scenes, for progress.
        let mut scenes_of: HashMap<String, Vec<usize>> = HashMap::new();
        let selectors = self.selectors(cast);
        let story_words: u64 = story.iter().map(|i| self.labels[*i].words).sum();

        if let Some(primary) = selectors.first() {
            map.shape = "selector".into();
            // Labels reachable only under one value of the selector.
            let reach_of: Vec<HashSet<usize>> = primary
                .values
                .iter()
                .map(|(value, _)| {
                    // Walk the story as this route sees it: jumps guarded by another value
                    // are not taken. Jumps guarded by this value also count as entry points,
                    // which covers day-select style screens outside the main line.
                    let mut seeds: Vec<usize> = self
                        .cond_jumps
                        .iter()
                        .filter(|(var, v, _)| *var == primary.var && v == value)
                        .filter_map(|(_, _, t)| self.by_name.get(t).copied())
                        .collect();
                    seeds.extend(start);
                    self.reach_as(&seeds, true, Some((primary.var.as_str(), value.as_str())))
                })
                .collect();
            let mut shared_words = story_words;
            for (vi, (value, text)) in primary.values.iter().enumerate() {
                let exclusive: Vec<usize> = reach_of[vi]
                    .iter()
                    .copied()
                    .filter(|l| reach_of.iter().enumerate().all(|(o, r)| o == vi || !r.contains(l)))
                    .collect();
                // Scenes only this route reaches, plus this route's lines inside shared scenes.
                let own: HashSet<usize> = exclusive.iter().copied().collect();
                let inline: u64 = self
                    .cond_words
                    .iter()
                    .filter(|((l, var, v), _)| *var == primary.var && v == value && !own.contains(l))
                    .map(|(_, w)| *w)
                    .sum();
                let words: u64 = exclusive.iter().map(|i| self.labels[*i].words).sum::<u64>() + inline;
                shared_words = shared_words.saturating_sub(words);
                let key = format!("sel:{}:{}", primary.var, value);
                for l in &exclusive {
                    owner.insert(*l, key.clone());
                }
                scenes_of.insert(key.clone(), exclusive.clone());
                let member = match_cast(cast, &[value.as_str(), text.as_deref().unwrap_or("")]);
                // `Route.Doc` names the route better than the choice text ("Go with Thistle").
                // Fall back to the choice only when the value says nothing (`1`, `a`).
                let token = value.rsplit('.').next().unwrap_or(value);
                let shown = if token.chars().filter(|c| c.is_alphabetic()).count() >= 3 {
                    humanize(token)
                } else {
                    text.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| humanize(token))
                };
                let uses = self.cond_uses.get(&primary.var).and_then(|v| v.get(value)).copied().unwrap_or(0);
                map.routes.push(ProposedRoute {
                    key,
                    name: format!("{} route", member.map(|m| m.name.clone()).unwrap_or(shown)),
                    ending_type: "other".into(),
                    character_id: member.map(|m| m.id.clone()),
                    confidence: if member.is_some() { "high" } else { "medium" }.into(),
                    reason: match &primary.prompt {
                        Some(p) if !p.trim().is_empty() => format!(
                            "Picked at the choice “{}”. {} later scenes check for it.",
                            p.trim(),
                            uses
                        ),
                        _ => format!("{} scenes check `{} is {}`.", uses, primary.var, value),
                    },
                    labels: exclusive.len() as u32,
                    word_count: words,
                    suggested: true,
                    ..Default::default()
                });
            }
            map.routes.insert(
                0,
                ProposedRoute {
                    key: "common".into(),
                    name: "Common route".into(),
                    ending_type: "other".into(),
                    confidence: "medium".into(),
                    reason: "Scenes every route passes through.".into(),
                    word_count: shared_words,
                    labels: (story.len() - owner.len()) as u32,
                    suggested: true,
                    ..Default::default()
                },
            );
            scenes_of.insert("common".into(), story.iter().copied().filter(|l| !owner.contains_key(l)).collect());
            map.notes.push(format!(
                "Routes are picked by the script variable `{}`, which {} scenes check.",
                primary.var, primary.uses
            ));

            // A second selector over the same values is a sub-route: who else is involved.
            if let Some(second) = selectors.get(1) {
                let shared = second.values.iter().filter(|(v, _)| primary.values.iter().any(|(p, _)| p == v)).count();
                let mut combos: Vec<ProposedRoute> = Vec::new();
                if shared >= 2 {
                    for (pv, ptext) in &primary.values {
                        let pm = match_cast(cast, &[pv.as_str(), ptext.as_deref().unwrap_or("")]);
                        for (sv, stext) in &second.values {
                            if sv == pv {
                                continue;
                            }
                            let sm = match_cast(cast, &[sv.as_str(), stext.as_deref().unwrap_or("")]);
                            let label = |m: Option<&CastMember>, v: &str| {
                                m.map(|m| m.name.clone()).unwrap_or_else(|| humanize(v.rsplit('.').next().unwrap_or(v)))
                            };
                            // What this combination adds: scenes called for it from the
                            // primary route's own scenes, plus its lines inside them.
                            let base = format!("sel:{}:{}", primary.var, pv);
                            let in_base = |l: &usize| owner.get(l) == Some(&base);
                            let seeds: Vec<usize> = self
                                .cond_calls
                                .iter()
                                .filter(|(var, v, _, from)| *var == second.var && v == sv && in_base(from))
                                .filter_map(|(_, _, t, _)| self.by_name.get(t).copied())
                                .collect();
                            let scenes = self.reach(&seeds, false);
                            scenes_of.insert(
                                format!("sel:{}:{}+{}:{}", primary.var, pv, second.var, sv),
                                scenes.iter().copied().collect(),
                            );
                            let words: u64 = scenes.iter().map(|i| self.labels[*i].words).sum::<u64>()
                                + self
                                    .cond_words
                                    .iter()
                                    .filter(|((l, var, v), _)| *var == second.var && v == sv && in_base(l))
                                    .map(|(_, w)| *w)
                                    .sum::<u64>();
                            // A variation with real content of its own is worth tracking.
                            let substantial = words >= 500;
                            combos.push(ProposedRoute {
                                key: format!("sel:{}:{}+{}:{}", primary.var, pv, second.var, sv),
                                name: format!("{} route: with {}", label(pm, pv), label(sm, sv)),
                                ending_type: "other".into(),
                                character_id: pm.map(|m| m.id.clone()),
                                confidence: if substantial { "medium" } else { "low" }.into(),
                                reason: format!(
                                    "A second choice sets `{}` inside this route{}.",
                                    second.var,
                                    if substantial { "" } else { ", but it changes very little" }
                                ),
                                labels: scenes.len() as u32,
                                word_count: words,
                                suggested: substantial,
                                ..Default::default()
                            });
                        }
                    }
                }
                // A flag that only colours one scene (`stargazing_d4tea`) would multiply
                // every route into near-identical copies: list only variations with content.
                combos.retain(|r| r.suggested);
                if !combos.is_empty() {
                    map.routes.extend(combos);
                    map.notes.push(format!(
                        "A second variable, `{}`, picks a variation within each route. Each combination is listed separately.",
                        second.var
                    ));
                }
            }

            // Named ending scenes (`sad_vandrel_ending`) are each character's other endings.
            let routed: HashSet<String> = map.routes.iter().filter_map(|r| r.character_id.clone()).collect();
            for (label, name, kind, member) in self.epilogue_routes(cast) {
                let Some(m) = member.filter(|m| routed.contains(&m.id)) else { continue };
                if name.ends_with(" route") {
                    continue;
                }
                let key = format!("end:{}", self.labels[label].name);
                let scenes = self.reach(&[label], true);
                scenes_of.entry(key.clone()).or_insert_with(|| scenes.iter().copied().collect());
                map.routes.push(ProposedRoute {
                    key,
                    name,
                    ending_type: kind.into(),
                    character_id: Some(m.id.clone()),
                    confidence: "medium".into(),
                    reason: format!("The script has an ending scene, `{}`.", self.labels[label].name),
                    labels: scenes.len() as u32,
                    word_count: scenes.iter().map(|i| self.labels[*i].words).sum(),
                    suggested: true,
                    ..Default::default()
                });
            }
        } else if free_roam && !self.epilogue_routes(cast).is_empty() {
            map.shape = "free_roam".into();
            for (label, name, kind, member) in self.epilogue_routes(cast) {
                let key = format!("end:{}", self.labels[label].name);
                let scenes = self.reach(&[label], true);
                for l in &scenes {
                    owner.entry(*l).or_insert_with(|| key.clone());
                }
                scenes_of.insert(key.clone(), scenes.iter().copied().collect());
                map.routes.push(ProposedRoute {
                    key,
                    name,
                    ending_type: kind.into(),
                    character_id: member.map(|m| m.id.clone()),
                    confidence: "medium".into(),
                    reason: format!("The script has an ending scene, `{}`.", self.labels[label].name),
                    labels: scenes.len() as u32,
                    word_count: scenes.iter().map(|i| self.labels[*i].words).sum(),
                    suggested: true,
                    ..Default::default()
                });
            }
            map.notes.push(
                "This game is free-roam: you choose where to go from on-screen maps, so VNCove found its routes from the epilogue and ending scenes in the script.".into(),
            );
        } else if (2..=20).contains(&endings.len()) {
            map.shape = "endings".into();
            // For every label, which endings it can still reach.
            let mut reaches: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); n];
            for e in &endings {
                for l in &main_flow {
                    if *l == *e || self.reach(&[*l], false).contains(e) {
                        reaches[*l].insert(*e);
                    }
                }
            }
            for e in &endings {
                let key = format!("end:{}", self.labels[*e].name);
                let exclusive: Vec<usize> =
                    main_flow.iter().copied().filter(|l| reaches[*l].len() == 1 && reaches[*l].contains(e)).collect();
                for l in &exclusive {
                    owner.insert(*l, key.clone());
                }
                scenes_of.insert(key.clone(), exclusive.clone());
                // Whose ending is it? The character who does most of the talking there.
                let mut lines: HashMap<&str, u32> = HashMap::new();
                for l in &exclusive {
                    for (speaker, count) in &self.labels[*l].speakers {
                        *lines.entry(speaker.as_str()).or_insert(0) += count;
                    }
                }
                let protagonist_vars: HashSet<String> =
                    cast.iter().filter(|m| m.role == "protagonist").filter_map(|m| m.var.clone()).collect();
                let spoken: u32 = lines.iter().filter(|(s, _)| !protagonist_vars.contains(**s)).map(|(_, c)| *c).sum();
                let lead = lines
                    .iter()
                    .filter(|(s, _)| !protagonist_vars.contains(**s))
                    .max_by_key(|(_, c)| **c)
                    .filter(|(_, c)| **c >= 20 && **c * 2 >= spoken)
                    .and_then(|(s, _)| cast.iter().find(|m| m.var.as_deref() == Some(*s) && m.role != "protagonist"));
                let name = &self.labels[*e].name;
                let kind = ending_kind(name);
                map.routes.push(ProposedRoute {
                    key,
                    name: humanize(name),
                    ending_type: kind.into(),
                    character_id: lead.map(|m| m.id.clone()),
                    confidence: if kind != "other" || norm(name).contains("end") { "medium" } else { "low" }.into(),
                    reason: format!("The story can stop at the script label `{}`.", name),
                    labels: exclusive.len() as u32,
                    word_count: exclusive.iter().map(|i| self.labels[*i].words).sum(),
                    suggested: true,
                    ..Default::default()
                });
            }
        } else {
            map.shape = "linear".into();
            scenes_of.insert("main".into(), story.iter().copied().collect());
            map.routes.push(ProposedRoute {
                key: "main".into(),
                name: "Main story".into(),
                ending_type: "other".into(),
                confidence: "medium".into(),
                reason: if endings.len() > 20 {
                    format!("The script can stop in {} places, too many to name as separate endings.", endings.len())
                } else {
                    "The script follows a single path from start to finish.".into()
                },
                labels: story.len() as u32,
                word_count: story_words,
                suggested: true,
                ..Default::default()
            });
        }

        // ---- decisions ----
        // What a choice does: its own block, plus the setup at the top of a label it jumps to.
        let effects_of = |choice: &ChoiceInfo| -> Vec<Assign> {
            let mut out = choice.assigns.clone();
            for target in &choice.jumps {
                if let Some(t) = self.by_name.get(target) {
                    out.extend(self.labels[*t].lead_assigns.iter().cloned());
                }
            }
            out
        };
        let points_vars: HashSet<String> = self
            .menus
            .iter()
            .flat_map(|m| m.choices.iter())
            .flat_map(&effects_of)
            .filter(|a| a.op != Op::Set && a.value.trim().parse::<f64>().is_ok() && is_measure(&a.var))
            .map(|a| a.var)
            .collect();
        let selector_var = selectors.first().map(|s| s.var.as_str());
        let second_var = selectors.get(1).map(|s| s.var.as_str());
        // Bookkeeping the engine or the gallery does, not something the reader chose.
        let is_engine_var =
            |var: &str| ["persistent.", "renpy.", "config.", "gui.", "preferences.", "_"].iter().any(|p| var.starts_with(p));
        let route_keys: HashSet<&str> = map.routes.iter().map(|r| r.key.as_str()).collect();
        let route_name = |key: &str| map.routes.iter().find(|r| r.key == key).map(|r| r.name.clone());
        let mut decisions: Vec<ProposedDecision> = Vec::new();

        for (mi, menu) in self.menus.iter().enumerate() {
            let Some(label_idx) = self.by_name.get(&menu.label).copied() else { continue };
            if !story.contains(&label_idx) {
                continue;
            }
            map.stats.menus += 1;
            map.stats.choices += menu.choices.len() as u32;

            let mut rows: Vec<ProposedDecision> = Vec::new();
            let mut signatures: HashSet<String> = HashSet::new();
            let targets: Vec<Option<&String>> = menu.choices.iter().map(|c| c.jumps.first()).collect();
            for (ci, choice) in menu.choices.iter().enumerate() {
                let mut effect = "neutral";
                let mut route_key: Option<String> = owner.get(&label_idx).cloned();
                let mut character_id: Option<String> = None;
                // `parts` is the exact effect, used to spot choices that all do the same thing;
                // `said` is the same in words a reader understands.
                let mut parts: Vec<String> = Vec::new();
                let mut said: Vec<String> = Vec::new();
                let mut leads_to: Option<String> = None;
                // Whose points this choice moves, for filing it under that person's route.
                let mut points_stem: Option<String> = None;

                for a in effects_of(choice).iter().filter(|a| !is_engine_var(&a.var)) {
                    match a.op {
                        Op::Set => {
                            if Some(a.var.as_str()) == second_var {
                                // A variation inside the route this menu belongs to.
                                if let (Some(base), Some(v)) = (owner.get(&label_idx), selector_value(&a.value)) {
                                    let key = format!("{}+{}:{}", base, a.var, v);
                                    if route_keys.contains(key.as_str()) {
                                        effect = "route_lock";
                                        leads_to = route_name(&key);
                                        route_key = Some(key);
                                    }
                                }
                            }
                            if Some(a.var.as_str()) == selector_var {
                                if let Some(v) = selector_value(&a.value) {
                                    let key = format!("sel:{}:{}", a.var, v);
                                    if route_keys.contains(key.as_str()) {
                                        effect = "route_lock";
                                        leads_to = route_name(&key);
                                        route_key = Some(key);
                                    }
                                }
                            }
                            parts.push(format!("sets {} to {}", a.var, a.value));
                            if leads_to.is_none() && self.tested.contains(&a.var) && !said.iter().any(|s| s == LATER) {
                                said.push(LATER.into());
                            }
                        }
                        Op::Add | Op::Sub => {
                            let who = cast_in_var(cast, &a.var);
                            if points_vars.contains(&a.var) && points_stem.is_none() {
                                points_stem = Some(points_subject(&a.var).split('’').next().unwrap_or("").to_lowercase());
                            }
                            if points_vars.contains(&a.var) {
                                if effect == "neutral" {
                                    let up = (a.op == Op::Add) != is_negative_measure(&a.var);
                                    effect = if up { "good" } else { "bad" };
                                }
                                if let Some(m) = who {
                                    character_id = Some(m.id.clone());
                                }
                            }
                            parts.push(format!("{}{} {}", if a.op == Op::Add { "+" } else { "-" }, a.value, a.var));
                            if !points_vars.contains(&a.var) {
                                // A counter, not a relationship: worth a word only if read later.
                                if self.tested.contains(&a.var) && !said.iter().any(|s| s == LATER) {
                                    said.push(LATER.into());
                                }
                                continue;
                            }
                            let amount = a.value.trim();
                            let subject = match who {
                                Some(m) => format!("{}’s {}", m.name, points_word(&a.var)),
                                None => points_subject(&a.var),
                            };
                            said.push(if a.op == Op::Add {
                                format!("Raises {subject} (+{amount})")
                            } else {
                                format!("Lowers {subject} (−{amount})")
                            });
                        }
                    }
                }
                for target in &choice.jumps {
                    // A jump into scenes only one route owns commits the reader to it.
                    if let Some(key) = self.by_name.get(target).and_then(|t| owner.get(t)) {
                        if route_key.as_deref() != Some(key.as_str()) || effect == "neutral" {
                            let from_shared = !owner.contains_key(&label_idx);
                            if from_shared {
                                effect = if key.starts_with("end:") && ending_kind(&key[4..]) == "bad" {
                                    "bad"
                                } else {
                                    "route_lock"
                                };
                                leads_to = route_name(key);
                                route_key = Some(key.clone());
                            }
                        }
                    }
                    parts.push(format!("goes to {}", target));
                }
                if let Some(name) = &leads_to {
                    said.insert(0, format!("Leads to {name}"));
                } else if let Some(Some(first)) = targets.get(ci) {
                    // Different choices jumping to different scenes that later rejoin.
                    if targets.iter().any(|t| t.is_some_and(|t| t != *first)) {
                        said.push("Plays a different scene".into());
                    }
                }
                // Free-roam routes are people: a choice that moves Vandrel's points belongs to
                // the Vandrel route even though no jump leads there.
                if route_key.is_none() && free_roam {
                    route_key = map
                        .routes
                        .iter()
                        .find(|r| {
                            (character_id.is_some() && r.character_id == character_id)
                                || points_stem.as_deref().is_some_and(|stem| {
                                    stem.len() >= 4 && r.name.to_lowercase().starts_with(stem) && r.name.ends_with(" route")
                                })
                        })
                        .map(|r| r.key.clone());
                }
                if character_id.is_none() {
                    character_id = route_key
                        .as_ref()
                        .and_then(|k| map.routes.iter().find(|r| &r.key == k))
                        .and_then(|r| r.character_id.clone());
                }
                signatures.insert(parts.join("; "));
                rows.push(ProposedDecision {
                    key: format!("m{}c{}", mi, ci),
                    choice_text: choice.text.clone(),
                    prompt: menu.prompt.clone().filter(|p| !p.trim().is_empty()),
                    effect: effect.into(),
                    outcome: (!said.is_empty()).then(|| said.join(". ")),
                    route_key,
                    character_id,
                    label: menu.label.clone(),
                    group: scene_group(&menu.label),
                    seen: false,
                    menu: MenuRef {
                        choices: menu.choices.iter().map(|c| c.text.clone()).collect(),
                        conditional: choice.conditional,
                        ids: Vec::new(),
                    },
                });
            }
            // Choices that all do the same thing only change a line or two of dialogue.
            if signatures.len() <= 1 && rows.iter().all(|r| r.effect == "neutral") {
                map.stats.flavour_menus += 1;
                continue;
            }
            if free_roam {
                // Hundreds of small menus: keep only the choices that move a relationship or a route.
                rows.retain(|r| r.effect != "neutral");
            }
            decisions.extend(rows);
        }
        map.decisions = decisions;

        if !points_vars.is_empty() {
            let mut vars: Vec<&str> = points_vars.iter().map(String::as_str).collect();
            vars.sort();
            let shown = if vars.len() > 6 {
                format!("{} and {} more", vars[..6].join(", "), vars.len() - 6)
            } else {
                vars.join(", ")
            };
            map.notes.push(format!(
                "Choices add or remove points in: {shown}. A points total, not one fork, decides what happens, so each of those choices is listed.",
            ));
        }
        if map.stats.flavour_menus > 0 {
            map.notes.push(format!(
                "{} choice{} only change a line or two and were left out.",
                map.stats.flavour_menus,
                if map.stats.flavour_menus == 1 { "" } else { "s" }
            ));
        }
        if map.shape == "linear" && map.stats.menus == 0 {
            map.notes.push("No choices were found: this reads as a kinetic novel with a single ending.".into());
        }
        // A route is finished once one of its last scenes was seen: a scene inside the route
        // that leads nowhere else inside it.
        for (key, labels) in scenes_of {
            let set: HashSet<usize> = labels.iter().copied().collect();
            let mut last: Vec<String> = labels
                .iter()
                .copied()
                .filter(|l| !self.successors(*l, false, None).iter().any(|s| set.contains(s) && s != l))
                .map(|l| self.labels[l].name.clone())
                .collect();
            if let Some(end) = key.strip_prefix("end:") {
                last = vec![end.to_string()];
            }
            let names = labels.iter().map(|l| self.labels[*l].name.clone()).collect();
            map.route_scenes.insert(key, (names, last));
        }
        map
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str, name: &str, var: &str, role: &str) -> CastMember {
        CastMember { id: id.into(), name: name.into(), var: Some(var.into()), aliases: vec![], role: role.into() }
    }

    fn cast() -> Vec<CastMember> {
        vec![
            member("p", "Kaelen", "mc", "protagonist"),
            member("a", "Aria Vance", "a", "main"),
            member("l", "Lyra", "ly", "main"),
        ]
    }

    #[test]
    fn selector_game_gets_one_route_per_value_and_the_choice_is_a_route_lock() {
        let src = r#"
label start:
    "Opening."
    call pick
    if route is Route.Aria:
        jump aria1
    elif route is Route.Lyra:
        jump lyra1

label pick:
    menu:
        "" "Who do you sit with?"
        "Aria":
            $ route = Route.Aria
        "Lyra":
            $ route = Route.Lyra
    return

label aria1:
    a "Hello there, it is good to see you."
    if route is Route.Aria:
        a "Again."
    if route is Route.Aria:
        a "And again."
    return

label lyra1:
    ly "Present and correct."
    if route is Route.Lyra:
        ly "Again."
    if route is Route.Lyra:
        ly "And again."
    return
"#;
        let map = map_from_sources(&[src.to_string()], &cast()).unwrap();
        assert_eq!(map.shape, "selector");
        let names: Vec<&str> = map.routes.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["Common route", "Aria Vance route", "Lyra route"]);
        let aria = &map.routes[1];
        assert_eq!(aria.character_id.as_deref(), Some("a"));
        assert_eq!(aria.confidence, "high");
        assert_eq!(aria.labels, 1);
        assert!(aria.reason.contains("Who do you sit with?"));

        assert_eq!(map.decisions.len(), 2);
        assert_eq!(map.decisions[0].choice_text, "Aria");
        assert_eq!(map.decisions[0].effect, "route_lock");
        assert_eq!(map.decisions[0].route_key.as_deref(), Some("sel:route:Route.Aria"));
        assert_eq!(map.decisions[0].prompt.as_deref(), Some("Who do you sit with?"));
        // The called menu's `return` is not an ending.
        assert_eq!(map.stats.endings, 2);
    }

    fn with_progress(src: &str, seen: Option<&[&str]>) -> RouteMap {
        let seen = seen.map(|names| SeenLabels { names: names.iter().map(|n| n.to_string()).collect(), ..Default::default() });
        apply_progress(map_from_sources(&[src.to_string()], &[]).unwrap(), seen.as_ref(), &ReadDialogue::default())
    }

    #[test]
    fn progress_comes_from_the_scenes_the_reader_has_seen() {
        let src = r#"
label start:
    "Opening."
    menu:
        "Open the door":
            jump door1
        "Walk away":
            jump away

label door1:
    "Inside."
    jump door2

label door2:
    "The end of the door route."
    return

label away:
    "You leave."
    return
"#;
        let map = with_progress(src, Some(&["start", "door1"]));
        assert!(map.progress_found);
        let row = |key: &str| map.routes.iter().find(|r| r.key == key).map(|r| (r.labels, r.seen_labels, r.finished));
        assert_eq!(row("end:door2"), Some((2, 1, false)));
        assert_eq!(row("end:away"), Some((1, 0, false)));

        let map = with_progress(src, Some(&["start", "door1", "door2"]));
        assert_eq!(map.routes.iter().find(|r| r.key == "end:door2").map(|r| r.finished), Some(true));
        assert_eq!(map.seen_total, 2);
        assert_eq!(
            map.seen_keys,
            vec!["door1".to_string(), "door2".to_string(), "start".to_string()]
        );

        let none = with_progress(src, None);
        assert!(!none.progress_found);
        assert!(none.notes.iter().any(|n| n.contains("No progress file")));
        assert!(none.seen_keys.is_empty());
    }

    fn packed(content: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(content).unwrap();
        z.finish().unwrap()
    }

    /// A game with one scene and three menus: `script.rpyc` has them as Ren'Py compiles them,
    /// and the reader's progress file lists what `seen` and `chosen` say.
    fn game_with_menus(readable: bool, revision: i64, seen: &str, chosen: &str) -> tempfile::TempDir {
        let goto = |label: &str| format!("(lp0\ncrenpy.ast\nJump\n)R}}(Vtarget\nV{label}\nVexpression\nI00\nuba");
        let stronger = "(lp0\ncrenpy.ast\nPython\n)R}(Vcode\nVstrength += 1\nuba";
        let item = |text: &str, cond: &str, block: &str| format!("(V{text}\nV{cond}\n{block}ta");
        let menu = |serial: u32, items: &str| {
            format!("crenpy.ast\nMenu\n)R}}(Vname\n(Vgame/script.rpy\nI{revision}\nI{serial}\ntVitems\n(lp1\n{items}uba")
        };
        let label = |name: &str, block: &str| format!("crenpy.ast\nLabel\n)R}}(Vname\nV{name}\nVblock\n(lp2\n{block}uba");
        let first = menu(1, &(item("Try the door", "True", stronger) + &item("Walk away", "True", &goto("away")) + &item("Break the lock", "strength > 3", &goto("door"))));
        let second = menu(2, &(item("Answer her", "True", &goto("door")) + &item("Say nothing", "True", &goto("away"))));
        let ends = ["door", "away"].map(|name| label(name, "crenpy.ast\nReturn\n)R}ba")).concat();
        let compiled = format!("(}}(lp3\n{}{}t.", label("start", &(first + &second)), ends);
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        std::fs::create_dir_all(game.join("saves")).unwrap();
        std::fs::write(game.join("script.rpyc"), packed(compiled.as_bytes())).unwrap();
        if readable {
            let source = "label start:\n    menu:\n        \"Try the door\":\n            $ strength += 1\n        \"Walk away\":\n            jump away\n        \"Break the lock\" if strength > 3:\n            jump door\n    menu:\n        \"Answer her\":\n            jump door\n        \"Say nothing\":\n            jump away\nlabel door:\n    return\nlabel away:\n    return\n";
            std::fs::write(game.join("script.rpy"), source).unwrap();
        }
        let progress = format!("}}(V_seen_ever\n}}(Vstart\nI01\n{seen}uV_chosen\n}}({chosen}uu.");
        std::fs::write(game.join("saves/persistent"), packed(progress.as_bytes())).unwrap();
        root
    }

    fn map_of(game: &tempfile::TempDir) -> RouteMap {
        map_routes(&crate::cores::SaveCtx { game_id: "g", game_path: game.path(), sandboxed: false, app_data: None }, &[]).unwrap()
    }

    fn reached(game: &tempfile::TempDir) -> (Vec<String>, u32) {
        let map = map_of(game);
        assert_eq!(map.decisions.len(), 5);
        (map.decisions.iter().filter(|d| d.seen).map(|d| d.choice_text.clone()).collect(), map.unclear_choices)
    }

    #[test]
    fn scenes_count_when_the_progress_file_has_only_the_hashes_of_their_names() {
        let game = game_with_menus(false, 42, "", "");
        let mut progress = b"}(V_seen_ever\n}(".to_vec();
        // What Ren'Py 8.5 writes for `_start`, `start` and `door`.
        for hash in [17613185073616922942u64, 17176051324315051295, 15876866985250868969] {
            progress.extend([0x8a, 9]);
            progress.extend(hash.to_le_bytes());
            progress.extend(b"\0I01\n");
        }
        progress.extend(b"uu.");
        std::fs::write(game.path().join("game/saves/persistent"), packed(&progress)).unwrap();
        let map = map_of(&game);
        assert_eq!(map.seen_keys, ["door", "start"]);
        assert_eq!(map.seen_total, 1);
        let finished = |key: &str| map.routes.iter().find(|r| r.key == key).map(|r| (r.seen_labels, r.finished));
        assert_eq!(finished("end:door"), Some((1, true)));
        assert_eq!(finished("end:away"), Some((0, false)));
    }

    const FIRST: &str = "(Vgame/script.rpy\nI42\nI1\nt";

    #[test]
    fn a_choice_counts_as_reached_once_its_menu_was_answered_and_not_when_the_scene_starts() {
        for readable in [false, true] {
            let none: [&str; 0] = [];
            assert_eq!(reached(&game_with_menus(readable, 42, "", "")), (none.map(String::from).to_vec(), 0));
            // The menu was answered. Its option with a condition may not have been on offer.
            let answered = game_with_menus(readable, 42, &format!("{FIRST}I01\n"), &format!("({FIRST}VWalk away\ntI01\n"));
            assert_eq!(reached(&answered), (vec!["Try the door".into(), "Walk away".into()], 1));
            // That option was picked, so it was on offer.
            let picked = game_with_menus(readable, 42, &format!("{FIRST}I01\n"), &format!("({FIRST}VBreak the lock\ntI01\n"));
            assert_eq!(reached(&picked), (vec!["Try the door".into(), "Walk away".into(), "Break the lock".into()], 0));
        }
    }

    #[test]
    fn choices_that_cannot_be_matched_to_the_progress_file_are_counted_and_stay_hidden() {
        let game = game_with_menus(true, 42, &format!("{FIRST}I01\n"), "");
        std::fs::remove_file(game.path().join("game/script.rpyc")).unwrap();
        assert_eq!(reached(&game), (vec![], 5));
    }

    #[test]
    fn a_menu_repeated_in_a_scene_counts_only_when_all_its_copies_were_answered() {
        let menu = |label: &str, serial| (("game/script.rpy".to_string(), 42, serial), label.to_string());
        let same = [menu("a", 1), menu("b", 2), menu("b", 3)];
        let menus = CompiledMenus::from([(vec!["Yes".into(), "No".into()], same.into())]);
        let find = |label: &str| {
            matching_menus(&menus, label, &["Yes!".into(), "No.".into()]).into_iter().map(|id| id.2).collect::<Vec<_>>()
        };
        assert_eq!(find("a"), [1]);
        assert_eq!(find("b"), [2, 3]);
        // Under a label the compiled script names differently, any of them could be meant.
        assert_eq!(find("c"), [1, 2, 3]);
        assert!(matching_menus(&menus, "a", &["Yes".into()]).is_empty());
        let many = (0..=MAX_SAME_MENUS as i64).map(|serial| menu("a", serial)).collect();
        assert!(matching_menus(&CompiledMenus::from([(vec!["Yes".into()], many)]), "a", &["Yes".into()]).is_empty());
    }

    #[test]
    fn a_pronoun_style_selector_is_not_mistaken_for_routes() {
        let src = r#"
label start:
    menu:
        "He":
            $ pronoun = "he"
        "She":
            $ pronoun = "she"
    if pronoun == "he":
        "One."
    if pronoun == "he":
        "Two."
    if pronoun == "she":
        "Three."
    if pronoun == "she":
        "Four."
    return
"#;
        let map = map_from_sources(&[src.to_string()], &cast()).unwrap();
        assert_eq!(map.shape, "linear");
        assert_eq!(map.routes.len(), 1);
    }

    #[test]
    fn several_endings_become_routes_with_a_guessed_kind() {
        let src = r#"
label start:
    "Opening."
    menu:
        "Open the door":
            jump lighthouseSuccess
        "Walk away":
            jump lighthouse_failure

label lighthouseSuccess:
    "You made it."
    return

label lighthouse_failure:
    "You did not."
    return
"#;
        let map = map_from_sources(&[src.to_string()], &[]).unwrap();
        assert_eq!(map.shape, "endings");
        let rows: Vec<(&str, &str)> = map.routes.iter().map(|r| (r.name.as_str(), r.ending_type.as_str())).collect();
        assert_eq!(rows, vec![("Lighthouse success", "good"), ("Lighthouse failure", "bad")]);
        assert_eq!(map.decisions.len(), 2);
        assert_eq!(map.decisions[0].effect, "route_lock");
        assert_eq!(map.decisions[0].route_key.as_deref(), Some("end:lighthouseSuccess"));
        assert_eq!(map.decisions[1].effect, "bad");
        assert_eq!(map.decisions[1].outcome.as_deref(), Some("Leads to Lighthouse failure"));
    }

    #[test]
    fn rejoining_branches_and_points_stay_linear_but_keep_their_decisions() {
        let src = r#"
label start:
    menu:
        "Compliment him":
            $ osric_love += 1
            jump path1
        "Say nothing":
            jump path2

label path1:
    "Path one."
    jump rejoin

label path2:
    "Path two."
    jump rejoin

label rejoin:
    menu:
        "Tea":
            "You have tea."
        "Coffee":
            "You have coffee."
    "The end."
    return
"#;
        let cast = vec![member("h", "Osric", "h", "main")];
        let map = map_from_sources(&[src.to_string()], &cast).unwrap();
        assert_eq!(map.shape, "linear");
        assert_eq!(map.routes[0].name, "Main story");
        // The tea/coffee menu changes nothing and is left out.
        assert_eq!(map.stats.menus, 2);
        assert_eq!(map.stats.flavour_menus, 1);
        assert_eq!(map.decisions.len(), 2);
        assert_eq!(map.decisions[0].effect, "good");
        assert_eq!(map.decisions[0].character_id.as_deref(), Some("h"));
        assert_eq!(map.decisions[0].outcome.as_deref(), Some("Raises Osric’s affection (+1). Plays a different scene"));
        assert!(map.notes.iter().any(|n| n.contains("osric_love")));
    }

    #[test]
    fn effects_at_the_top_of_a_jumped_to_scene_count_for_the_choice() {
        // The point is given in the scene the choice leads to.
        let src = r#"
label start:
    menu:
        "Let it go":
            jump path1
        "Stand up to them":
            jump path2

label path1:
    "You keep quiet."
    $ osric_love += 5
    jump rejoin

label path2:
    $ osric_love += 1
    "You speak up."
    jump rejoin

label rejoin:
    if osric_love >= 1:
        "He smiles."
    return
"#;
        let cast = vec![member("h", "Osric", "h", "main")];
        let map = map_from_sources(&[src.to_string()], &cast).unwrap();
        let rows: Vec<(&str, &str, Option<&str>)> = map
            .decisions
            .iter()
            .map(|d| (d.choice_text.as_str(), d.effect.as_str(), d.outcome.as_deref()))
            .collect();
        assert_eq!(
            rows,
            vec![
                // The += after dialogue in path1 is part of the scene, not of the choice.
                ("Let it go", "neutral", Some("Plays a different scene")),
                ("Stand up to them", "good", Some("Raises Osric’s affection (+1). Plays a different scene")),
            ]
        );
        assert_eq!(map.decisions[1].character_id.as_deref(), Some("h"));
    }

    #[test]
    fn a_flag_that_a_later_scene_checks_is_reported_in_plain_words() {
        let src = r#"
label start:
    menu:
        "Read the files":
            $ knows_truth = True
        "Leave them":
            $ distracted = True
    "Later."
    if not knows_truth:
        "You miss the clue."
    return
"#;
        let map = map_from_sources(&[src.to_string()], &[]).unwrap();
        let outcomes: Vec<Option<&str>> = map.decisions.iter().map(|d| d.outcome.as_deref()).collect();
        // Only the flag something reads later is worth a word; neither leaks code.
        assert_eq!(outcomes, vec![Some(LATER), None]);
    }

    #[test]
    fn a_minigame_variable_is_never_a_route_selector() {
        // A tabletop minigame cycles `enemy_name` between characters many times over; it
        // looks like a route picker but isn't one.
        let src = r#"
label start:
    call pick
    return

label pick:
    menu:
        "Attack Aria":
            $ enemy_name = "Aria"
        "Attack Lyra":
            $ enemy_name = "Lyra"
    if enemy_name == "Aria":
        a "Ow."
    if enemy_name == "Aria":
        a "Ow again."
    if enemy_name == "Lyra":
        ly "Ouch."
    if enemy_name == "Lyra":
        ly "Ouch again."
    return
"#;
        let map = map_from_sources(&[src.to_string()], &cast()).unwrap();
        assert_ne!(map.shape, "selector");
        assert!(map.routes.iter().all(|r| !r.name.contains("Aria route")));
    }

    #[test]
    fn a_free_roam_game_gets_its_routes_from_epilogue_scenes() {
        // Scenes are reached from an on-screen map,
        // so `start` reaches almost nothing, but every route ends in a named epilogue.
        let mut src = String::from("label start:\n    $ vandrlike = 0\n    return\n");
        for n in 0..60 {
            src.push_str(&format!("label day{n}_scene:\n    \"Scene {n}.\"\n    return\n"));
        }
        src.push_str(
            "label epi_vandrel_1:\n    \"Vandrel's ending.\"\n    return\n\
             label epi_show_next_card:\n    return\n\
             label ending_d22vale:\n    return\n\
             label neutral_bad_ending:\n    Osr_pr \"First line.\"\n    Osr_pr \"Second line.\"\n    Osr_pr \"Third line.\"\n    Osr_pr \"Fourth line.\"\n    Osr_pr \"Fifth line.\"\n    MC \"Okay.\"\n    return\n\
             label dor_breakfast:\n    Dor_pr \"One.\"\n    Dor_pr \"Two.\"\n    Dor_pr \"Three.\"\n    Dor_pr \"Four.\"\n    Dor_pr \"Five.\"\n    jump sad_dorian_ending\n\
             label sad_dorian_ending:\n    \"Dorian leaves.\"\n    return\n\
             label park:\n    menu:\n        \"Smile at Vandrel\":\n            $ vandrlike += 1\n        \"Stay quiet\":\n            pass\n    return\n",
        );
        let cast = vec![
            member("ch", "Vandrel", "Vand", "main"),
            member("ba", "Baron Tamsin", "Osr", "main"),
            member("sp", "Dorian", "Dor", "main"),
            member("mc", "Protagonist", "MC", "protagonist"),
        ];
        let map = map_from_sources(&[src], &cast).unwrap();
        assert_eq!(map.shape, "free_roam");
        let rows: Vec<(&str, &str, Option<&str>)> =
            map.routes.iter().map(|r| (r.name.as_str(), r.ending_type.as_str(), r.character_id.as_deref())).collect();
        assert_eq!(
            rows,
            vec![
                ("Vandrel route", "other", Some("ch")),
                // Whose ending it is comes from who talks there; a scene that plays out
                // either way is not forced into "bad".
                ("Baron Tamsin: neutral or bad ending", "other", Some("ba")),
                ("Dorian: sad ending", "bad", Some("sp")),
            ]
        );
        // Only the choice that moves a relationship is kept.
        assert_eq!(map.decisions.len(), 1);
        assert_eq!(map.decisions[0].outcome.as_deref(), Some("Raises Vandrel’s affection (+1)"));
    }

    #[test]
    fn a_kinetic_novel_is_one_route_and_screens_are_not_labels() {
        let src = r#"
screen say(who, what):
    label _("Dialogue"):
        style "say_label"
    textbutton "Skip" action Jump("credits")

label start:
    e "A long story with no choices at all."
    jump credits

label credits:
    "Thanks for reading."
    return
"#;
        let map = map_from_sources(&[src.to_string()], &[]).unwrap();
        assert_eq!(map.shape, "linear");
        assert_eq!(map.stats.labels, 2);
        assert_eq!(map.stats.menus, 0);
        assert!(map.notes.iter().any(|n| n.contains("kinetic")));
    }

    #[test]
    fn unreadable_or_empty_scripts_give_no_map() {
        assert!(map_from_sources(&[], &[]).is_none());
        assert!(map_from_sources(&["define e = Character('E')".to_string()], &[]).is_none());
    }

    fn manual(path: &str) -> crate::cores::SaveCtx<'_> {
        crate::cores::SaveCtx { game_id: "manual", game_path: Path::new(path), sandboxed: false, app_data: None }
    }

    /// Manual check against real installs:
    /// `VNCOVE_ROUTE_SCAN_DIRS="/path/a|/path/b" cargo test real_games -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_games() {
        let Ok(dirs) = std::env::var("VNCOVE_ROUTE_SCAN_DIRS") else { return };
        for dir in dirs.split('|').filter(|d| !d.is_empty()) {
            println!("\n=== {dir}");
            match map_routes(&manual(dir), &[]) {
                None => println!("  no readable scripts"),
                Some(map) => {
                    println!("  shape={} stats={:?}", map.shape, map.stats);
                    for r in &map.routes {
                        println!(
                            "  ROUTE [{}{}] {} ({}) labels={} words={} :: {}",
                            r.confidence,
                            if r.suggested { "" } else { ", unticked" },
                            r.name,
                            r.ending_type,
                            r.labels,
                            r.word_count,
                            r.reason
                        );
                    }
                    for d in map.decisions.iter().take(40) {
                        println!(
                            "  DECISION [{}{}] @{} route={:?} outcome={:?} textlen={}",
                            if d.seen { "reached, " } else { "" },
                            d.effect,
                            d.label,
                            d.route_key,
                            d.outcome,
                            d.choice_text.chars().count()
                        );
                    }
                    let count = |of: fn(&ProposedDecision) -> bool| map.decisions.iter().filter(|d| of(d)).count();
                    println!(
                        "  decisions total={} reached={} unclear={} without a compiled menu={} with several={}",
                        map.decisions.len(),
                        count(|d| d.seen),
                        map.unclear_choices,
                        count(|d| d.menu.ids.is_empty()),
                        count(|d| d.menu.ids.len() > 1)
                    );
                    for n in &map.notes {
                        println!("  NOTE {n}");
                    }
                }
            }
        }
    }

    /// Manual end-to-end check against a real library, cast included (opened read-only):
    /// `VNCOVE_ROUTE_SCAN_DB=/path/vn_reader.db cargo test real_library -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_library() {
        let Ok(db_path) = std::env::var("VNCOVE_ROUTE_SCAN_DB") else { return };
        let conn = rusqlite::Connection::open_with_flags(&db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("open library read-only");
        let mut stmt = conn.prepare("SELECT id, title, path FROM games WHERE engine = 'renpy' ORDER BY title").unwrap();
        let games: Vec<(String, String, String)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .flatten()
            .collect();
        for (id, title, path) in games {
            let characters = crate::db::list_game_characters(&conn, &id).unwrap_or_default();
            let names: HashMap<String, String> = characters.iter().map(|c| (c.id.clone(), c.name.clone())).collect();
            let cast = cast_from_characters(characters);
            let started = std::time::Instant::now();
            let map = map_routes(&manual(&path), &cast);
            if let Some(m) = &map {
                let again = std::time::Instant::now();
                let _ = map_routes(&manual(&path), &cast);
                let json = serde_json::to_string(m).map(|j| j.len()).unwrap_or(0);
                let seen = m.decisions.iter().filter(|d| d.seen).count();
                println!(
                    "  GUIDE {} choices ({} reached), {} KB, cached reload {} ms",
                    m.decisions.len(),
                    seen,
                    json / 1024,
                    again.elapsed().as_millis()
                );
                for r in m.routes.iter().filter(|r| r.seen_labels > 0) {
                    println!("  PROGRESS {} {}/{}{}", r.name, r.seen_labels, r.labels, if r.finished { " finished" } else { "" });
                }
            }
            println!("\n=== {title} ({} cast, {} ms)", cast.len(), started.elapsed().as_millis());
            let Some(map) = map else {
                println!("  no readable scripts");
                continue;
            };
            println!("  shape={} {:?}", map.shape, map.stats);
            for r in &map.routes {
                println!(
                    "  ROUTE [{}{}] {} | kind={} | char={} | ~{} min",
                    r.confidence,
                    if r.suggested { "" } else { ", unticked" },
                    r.name,
                    r.ending_type,
                    r.character_id.as_ref().and_then(|c| names.get(c)).map(String::as_str).unwrap_or("-"),
                    r.word_count / 180
                );
            }
            let by_effect = |e: &str| map.decisions.iter().filter(|d| d.effect == e).count();
            println!(
                "  DECISIONS {} (route_lock {}, good {}, bad {}, neutral {}), {} tied to a route",
                map.decisions.len(),
                by_effect("route_lock"),
                by_effect("good"),
                by_effect("bad"),
                by_effect("neutral"),
                map.decisions.iter().filter(|d| d.route_key.is_some()).count()
            );
            for n in &map.notes {
                println!("  NOTE {n}");
            }
        }
    }

    #[test]
    fn helpers_parse_the_statement_forms_they_claim() {
        assert_eq!(parse_label("start:"), Some("start".into()));
        assert_eq!(parse_label("scene1(x=1):"), Some("scene1".into()));
        assert_eq!(parse_label("_(\"Text\"):"), None);
        assert_eq!(parse_target("doc3 from _call_doc3"), Some("doc3".into()));
        assert_eq!(parse_target("screen picker"), None);
        assert_eq!(parse_target("expression target"), None);
        assert_eq!(humanize("outsideLighthouseSuccess"), "Outside lighthouse success");
        assert_eq!(humanize("End_screen1"), "End screen 1");
        assert_eq!(scene_group("Day12_Pellam"), "Day 12");
        assert_eq!(scene_group("d22vale"), "Day 22");
        assert_eq!(scene_group("cap1_day2_path1"), "Day 2");
        assert_eq!(scene_group("chapter03_intro"), "Chapter 3");
        assert_eq!(scene_group("doc7"), "");
        assert_eq!(points_subject("osric_love"), "Osric’s affection");
        assert_eq!(points_subject("aff_mira"), "Mira’s affection");
        assert_eq!(points_subject("courage"), "courage");
        assert_eq!(points_subject("pellamlike"), "Pellam’s affection");
        assert_eq!(points_subject("\u{212a}\u{212a}愛like"), "\u{212a}\u{212a}愛’s affection");
        assert_eq!(points_subject("doridislike"), "Dori’s dislike");
        assert!(!is_measure("pel_counter_3"));
        assert!(is_measure("vandrlike"));
        let cast = vec![member("ch", "Vandrel", "Vand", "main"), member("sp", "Dorian", "Dor", "main")];
        assert_eq!(cast_in_var(&cast, "vandrlike").map(|m| m.id.as_str()), Some("ch"));
        assert_eq!(cast_in_var(&cast, "doridislike").map(|m| m.id.as_str()), Some("sp"));
        assert_eq!(cast_in_var(&cast, "VandrelLove").map(|m| m.id.as_str()), Some("ch"));
        assert!(cast_in_var(&cast, "coins_total").is_none());
        assert_eq!(points_word("vandrdislike"), "dislike");
        assert!(is_negative_measure("Vandrel_Distrust"));
        assert_eq!(python_targets("action Jump(\"credits\")"), vec![(true, "credits".to_string())]);
        assert_eq!(python_targets("renpy.jump('next')"), vec![(true, "next".to_string())]);
        let a = parse_assign("selectedRoute = Route.Doc").unwrap();
        assert_eq!((a.var.as_str(), a.op, a.value.as_str()), ("selectedRoute", Op::Set, "Route.Doc"));
        assert!(parse_assign("x == 3").is_none());
    }
}
