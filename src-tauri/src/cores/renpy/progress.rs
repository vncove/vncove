//! What the reader has already seen, read from the game's own `persistent` file.
//!
//! Ren'Py records every label the player has passed through in `persistent._seen_ever`
//! (label name -> True), across all saves and playthroughs. VNCove reads it to tell how far
//! into each route the reader is, without asking them to tick anything off. Newer versions
//! of Ren'Py (`config.hash_seen`) write a hash of the name instead of the name.
//!
//! The file is a zlib-compressed pickle; it is only ever read, never written.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use flate2::read::ZlibDecoder;

use super::pickle;
use super::saves::own_save_dirs;
use crate::cores::SaveCtx;
use crate::game_files::GameFiles;

/// Largest `persistent` file VNCove will decompress. Even long games stay under a few MB.
const MAX_PERSISTENT: u64 = 64 * 1024 * 1024;

/// Most statements queued while looking for dialogue the reader has seen.
const MAX_WAITING: usize = 5_000_000;

/// The labels the reader has seen, by name or by the hash of the name.
#[derive(Default)]
pub struct SeenLabels {
    pub(super) names: HashSet<String>,
    /// Those of statements are in here too.
    pub(super) hashes: HashSet<u64>,
}

impl SeenLabels {
    pub fn contains(&self, label: &str) -> bool {
        self.names.contains(label)
            || (!self.hashes.is_empty() && !label.starts_with('_') && self.hashes.contains(&hash64(label)))
    }

    /// The names of the seen labels. A hash only has one when its label is in `known`.
    pub fn names<'a>(&'a self, known: &'a [String]) -> BTreeSet<&'a str> {
        let hashed = known.iter().filter(|label| self.contains(label));
        self.names.iter().chain(hashed).map(String::as_str).collect()
    }
}

/// Labels seen in any of this game's `persistent` files, or `None` when no file was found
/// or none could be read (the game has never been run, or its data is somewhere else).
pub fn seen_labels(ctx: &SaveCtx<'_>) -> Option<SeenLabels> {
    let (files, dirs) = own_save_dirs(ctx);
    let mut seen = SeenLabels::default();
    let mut read_any = false;
    for dir in dirs {
        if let Some(labels) = read_persistent(&files, &dir.join("persistent")) {
            read_any = true;
            seen.names.extend(labels.names);
            seen.hashes.extend(labels.hashes);
        }
    }
    read_any.then_some(seen)
}

fn persistent_bytes(files: &GameFiles, path: &Path) -> Option<Vec<u8>> {
    let mut raw = Vec::new();
    ZlibDecoder::new(files.open(path).ok()?).take(MAX_PERSISTENT).read_to_end(&mut raw).ok()?;
    Some(raw)
}

fn read_persistent(files: &GameFiles, path: &Path) -> Option<SeenLabels> {
    labels_from_persistent(&persistent_bytes(files, path)?)
}

/// Ren'Py's name for a compiled statement: file, revision and serial number.
pub(super) type StatementId = (String, i64, i64);

/// The menus of the compiled scripts by the `choice_key`s of their choices: the statement of
/// each one, and the scene it is in.
pub(super) type CompiledMenus = HashMap<Vec<String>, BTreeMap<StatementId, String>>;

/// A choice's text without what differs between a script and its compiled copy, such as
/// spacing and quotes.
pub(super) fn choice_key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

/// `choice_key` for text that Ren'Py has already read: its line break was `\n` in the script.
fn compiled_choice_key(text: &str) -> String {
    choice_key(&text.replace('\n', "n"))
}

/// Match the full compiled statement identity. A visited label can contain
/// multiple mutually exclusive branches, so it never counts as dialogue.
#[derive(Default)]
pub(super) struct ReadDialogue {
    statements: HashSet<StatementId>,
    hashes: HashSet<u64>,
    /// The options the reader has picked, with their menus.
    chosen: HashSet<(StatementId, String)>,
    speakers: HashSet<String>,
    /// Filled by `collect` when it was asked for.
    menus: Option<CompiledMenus>,
}

fn statement_id(value: &pickle::Value) -> Option<StatementId> {
    let pickle::Value::Tuple(parts) = value else { return None };
    let [file, revision, serial] = parts.as_slice() else { return None };
    Some((file.text()?, revision.as_int()?, serial.as_int()?))
}

/// Ren'Py's `astsupport.hash64`: the string form of a name, one Unicode code point at a time.
fn hash64(name: &str) -> u64 {
    name.chars().fold(0xcbf29ce484222325u64, |h, ch| (h ^ ch as u64).wrapping_mul(0x100000001b3))
}

// Python's string form of a statement's name includes the tuple's punctuation and quotes.
fn seen_hash((file, version, serial): &StatementId) -> u64 {
    let quote = if file.contains('\'') && !file.contains('"') { '"' } else { '\'' };
    let escaped = file.replace('\\', "\\\\").replace(quote, &format!("\\{quote}"));
    hash64(&format!("({quote}{escaped}{quote}, {version}, {serial})"))
}

fn unsigned_key(key: &pickle::Value) -> Option<u64> {
    match key {
        pickle::Value::Int(n) => u64::try_from(*n).ok(),
        // Python writes a ninth zero sign byte for positive values above i64::MAX.
        pickle::Value::BigInt(bytes) if bytes.len() == 9 && bytes[8] == 0 =>
            Some(u64::from_le_bytes(bytes[..8].try_into().ok()?)),
        _ => None,
    }
}

fn node_id(node: &pickle::Value) -> Option<StatementId> {
    node.attr("_name").as_ref().and_then(statement_id)
        .or_else(|| node.attr("name").as_ref().and_then(statement_id))
        .or_else(|| Some((node.attr("filename")?.text()?, node.attr("name_version")?.as_int()?,
            node.attr("name_serial")?.as_int()?)))
}

impl ReadDialogue {
    pub fn load(ctx: &SaveCtx<'_>) -> Self {
        let mut result = Self::default();
        let (files, dirs) = own_save_dirs(ctx);
        for dir in dirs {
            let Some(raw) = persistent_bytes(&files, &dir.join("persistent")) else { continue };
            let Ok(root) = pickle::loads(&raw) else { continue };
            if let Some(seen) = root.attr("_seen_ever").or_else(|| root.get("_seen_ever")) {
                for (key, value) in seen.entries() {
                    if value.as_int() == Some(1) {
                        if let Some(id) = statement_id(&key) {
                            result.statements.insert(id);
                        } else if let Some(hash) = unsigned_key(&key) {
                            result.hashes.insert(hash);
                        }
                    }
                }
            }
            if let Some(chosen) = root.attr("_chosen").or_else(|| root.get("_chosen")) {
                for (key, _) in chosen.entries() {
                    if let [menu, text] = key.items().as_slice() {
                        if let (Some(id), Some(text)) = (statement_id(menu), text.text()) {
                            result.chosen.insert((id, compiled_choice_key(&text)));
                        }
                    }
                }
            }
        }
        result
    }

    /// For listing the menus of the compiled scripts, whatever the reader has seen.
    pub fn listing_menus() -> Self {
        Self { menus: Some(CompiledMenus::default()), ..Self::default() }
    }

    pub fn into_menus(self) -> CompiledMenus {
        self.menus.unwrap_or_default()
    }

    pub fn wants_compiled(&self) -> bool {
        self.menus.is_some() || !self.statements.is_empty() || !self.hashes.is_empty()
    }

    /// Ren'Py notes a menu's statement when the reader has answered it.
    pub fn has_seen(&self, id: &StatementId) -> bool {
        self.statements.contains(id) || (!self.hashes.is_empty() && self.hashes.contains(&seen_hash(id)))
    }

    pub fn has_chosen(&self, id: &StatementId, choice: &str) -> bool {
        self.chosen.contains(&(id.clone(), choice_key(choice)))
    }

    fn list_menu(&mut self, node: &pickle::Value, label: &str) {
        let Some(menus) = &mut self.menus else { return };
        let Some(id) = node_id(node) else { return };
        let choices: Vec<String> = node.attr("items").map(|items| items.items()).unwrap_or_default().iter()
            .map(|item| item.items())
            // A line without a block is the question, not a choice.
            .filter(|parts| parts.get(2).is_some_and(|block| !block.is_none()))
            .map(|parts| compiled_choice_key(&parts[0].text().unwrap_or_default()))
            .collect();
        menus.entry(choices).or_default().entry(id).or_insert_with(|| label.to_string());
    }

    pub fn heard(&self, variable: &str) -> bool {
        self.speakers.contains(variable)
    }

    pub fn collect(&mut self, nodes: &[pickle::Value]) {
        if !self.wants_compiled() { return; }
        // Read in the order of the script, so that each menu is under the label above it.
        let mut label = String::new();
        let mut stack: Vec<_> = nodes.iter().rev().cloned().collect();
        let mut visited = HashSet::new();
        // One block can be listed in many places, so what waits to be read is limited too.
        while let Some(node) = stack.pop().filter(|_| stack.len() < MAX_WAITING) {
            let pickle::Value::Object(object) = &node else { continue };
            if !visited.insert(std::rc::Rc::as_ptr(object)) { continue; }
            match node.class_name().as_deref() {
                Some("Say" | "TranslateSay") => {
                    let Some(id) = node_id(&node) else { continue };
                    if self.has_seen(&id) {
                        if let Some(who) = node.attr("who").and_then(|v| v.text()) {
                            self.speakers.insert(who);
                        }
                    }
                }
                Some("If" | "Menu") => {
                    if node.class_name().as_deref() == Some("Menu") {
                        self.list_menu(&node, &label);
                    }
                    let (field, index) = if node.class_name().as_deref() == Some("If") {
                        ("entries", 1)
                    } else { ("items", 2) };
                    if let Some(branches) = node.attr(field) {
                        for branch in branches.items().iter().rev() {
                            if let Some(block) = branch.items().get(index) {
                                stack.extend(block.items().into_iter().rev());
                            }
                        }
                    }
                }
                Some("Label" | "While" | "Translate" | "Init") => {
                    if node.class_name().as_deref() == Some("Label") {
                        label = node.attr("_name").or_else(|| node.attr("name")).and_then(|n| n.text()).unwrap_or_default();
                    }
                    if let Some(block) = node.attr("block") { stack.extend(block.items().into_iter().rev()); }
                }
                _ => {}
            }
        }
    }
}

/// `_seen_ever` keys that are label names or hashes. Statement ids (tuples or numbers as text)
/// and the names of the engine's own labels (`_start`, `_main_menu`) are left out.
fn labels_from_persistent(raw: &[u8]) -> Option<SeenLabels> {
    let root = pickle::loads(raw).ok()?;
    let seen = root.attr("_seen_ever").or_else(|| root.get("_seen_ever"))?;
    let mut labels = SeenLabels::default();
    for (key, _) in seen.entries() {
        if let Some(hash) = unsigned_key(&key) {
            labels.hashes.insert(hash);
        } else if let Some(name) = key.as_str().filter(|k| !k.starts_with('_') && !k.chars().all(|c| c.is_ascii_digit())) {
            labels.names.insert(name.to_string());
        }
    }
    Some(labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_hashed_statement_ids_across_pickle_integer_widths() {
        let hash = 18032401280178592676u64;
        assert_eq!(seen_hash(&("game/script.rpy".into(), 42, 1)), hash);
        assert_eq!(seen_hash(&("game/é.rpy".into(), 42, 1)), 2583837836545760242);
        let mut raw = vec![0x80, 2, 0x8a, 9];
        raw.extend(hash.to_le_bytes());
        raw.extend([0, b'.']);
        assert_eq!(unsigned_key(&pickle::loads(&raw).unwrap()), Some(hash));
        assert_eq!(unsigned_key(&pickle::Value::Int(17)), Some(17));
        assert_eq!(unsigned_key(&pickle::Value::Int(-1)), None);
        let mut history = ReadDialogue::default();
        history.hashes.insert(hash);
        for (who, serial) in [("heard", 1), ("unheard", 2)] {
            let node = format!("crenpy.ast\nSay\n)R}}V_name\nNsVfilename\nVgame/script.rpy\nsVname_version\nI42\nsVname_serial\nI{serial}\nsVwho\nV{who}\nsb.");
            history.collect(&[pickle::loads(node.as_bytes()).unwrap()]);
        }
        assert!(history.heard("heard"));
        assert!(!history.heard("unheard"));
    }

    #[test]
    fn reads_seen_labels_from_a_persistent_object() {
        // A `Persistent` instance whose state holds `_seen_ever`, pickled at protocol 2:
        // label names, an engine label, a numeric statement id and a tuple statement id.
        let raw: &[u8] = b"\x80\x02crenpy.persistent\nPersistent\nq\x00)\x81q\x01}q\x02X\n\x00\x00\x00_seen_everq\x03crenpy.revertable\nRevertableDict\nq\x04)\x81q\x05(X\x04\x00\x00\x00day1q\x06\x88X\x07\x00\x00\x00dafter3q\x07\x88X\x06\x00\x00\x00_startq\x08\x88X\x05\x00\x00\x0012345q\t\x88X\x03\x00\x00\x00abcK\x01\x86q\n\x88usb.";
        let labels = labels_from_persistent(raw).unwrap();
        assert_eq!(labels.names(&[]), BTreeSet::from(["dafter3", "day1"]));
        assert!(labels.contains("day1") && !labels.contains("day2"));
    }

    #[test]
    fn a_seen_label_is_found_by_the_hash_of_its_name() {
        // `_start`, `start`, and the statement of the test above.
        let hashes = HashSet::from([17613185073616922942, 17176051324315051295, 18032401280178592676]);
        let seen = SeenLabels { names: HashSet::from(["day1".into()]), hashes };
        assert!(seen.contains("start") && seen.contains("day1"));
        assert!(!seen.contains("_start") && !seen.contains("day2"));
        let known = ["_start", "day2", "start"].map(String::from);
        assert_eq!(seen.names(&known), BTreeSet::from(["day1", "start"]));
    }

    #[test]
    fn unreadable_files_give_nothing() {
        assert!(labels_from_persistent(b"not a pickle").is_none());
        // A pickle with no `_seen_ever` at all.
        assert!(labels_from_persistent(b"\x80\x02}q\x00.").is_none());
    }
}

/// Read custom save-page names from `persistent._file_page_name` (e.g. `"1" -> "Dorian"`).
pub fn save_page_names_in_dir(files: &GameFiles, save_dir: &Path) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let path = save_dir.join("persistent");
    let Ok(packed) = files.read(&path) else { return out };
    let mut raw = Vec::new();
    if ZlibDecoder::new(packed.as_slice()).take(MAX_PERSISTENT).read_to_end(&mut raw).is_err() {
        return out;
    }
    let Ok(root) = pickle::loads(&raw) else { return out };
    let Some(pages) = root.attr("_file_page_name").or_else(|| root.get("_file_page_name")) else {
        return out;
    };
    for (k, v) in pages.entries() {
        if let (Some(key), Some(val)) = (k.as_str(), v.as_str()) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                out.insert(key.to_string(), trimmed.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod real {
    /// `VNCOVE_SEEN_GAMES="/path/a|/path/b" cargo test seen_in_real_games -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn seen_in_real_games() {
        let Ok(dirs) = std::env::var("VNCOVE_SEEN_GAMES") else { return };
        for dir in dirs.split('|') {
            let seen = super::seen_labels(&crate::cores::SaveCtx {
                game_id: "g", game_path: std::path::Path::new(dir), sandboxed: true, app_data: None,
            });
            let Some(seen) = seen else { println!("{dir}: no progress file"); continue };
            let names = seen.names(&[]);
            println!("{dir}: {} labels, e.g. {:?}; {} hashes", names.len(), names.iter().take(8).collect::<Vec<_>>(), seen.hashes.len());
        }
    }
}
