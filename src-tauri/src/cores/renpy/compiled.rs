//! Read Ren'Py games that ship only compiled scripts (`.rpyc`) or keep them in `.rpa` archives.
//!
//! A compiled script is the parsed statement tree, pickled. This module rebuilds plain Ren'Py
//! script text from that tree, covering only what VNCove's scanners read: labels, dialogue,
//! menus, jumps, calls, returns, conditions, `$` code and literal image definitions and shows. Dynamic images,
//! transitions, screens and styles are left out. The text is never written to disk.

use crate::game_files::GameFiles;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};

use flate2::read::ZlibDecoder;

use super::pickle::{self, Value};

/// Largest compiled script or archive index VNCove will decompress (a script is rarely over 5 MB).
const MAX_DECOMPRESSED: u64 = 64 * 1024 * 1024;

fn inflate(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    ZlibDecoder::new(data).take(MAX_DECOMPRESSED).read_to_end(&mut out).ok()?;
    Some(out)
}

/// Rebuild script text from the bytes of a `.rpyc` file. `None` if it isn't one.
pub fn rpyc_to_source(bytes: &[u8]) -> Option<String> {
    decode_script(bytes, None)
}

pub(super) fn decode_script(bytes: &[u8], dialogue: Option<&mut super::progress::ReadDialogue>) -> Option<String> {
    let stmts = script_nodes(bytes)?;
    if let Some(history) = dialogue { history.collect(&stmts); }
    let mut out = Source::default();
    emit_block(&stmts, 0, &mut out);
    (!out.text.trim().is_empty()).then_some(out.text)
}

pub(super) fn script_nodes(bytes: &[u8]) -> Option<Vec<Value>> {
    let tree = if let Some(rest) = bytes.strip_prefix(b"RENPY RPC2") {
        // A table of (slot, start, length) records, ended by slot 0. Slot 1 is the statement
        // tree; slot 2, where present, is a copy for other Python versions.
        let mut slots: Vec<(u32, usize, usize)> = Vec::new();
        let mut pos = 0usize;
        while pos + 12 <= rest.len() {
            let n = |o: usize| u32::from_le_bytes(rest[pos + o..pos + o + 4].try_into().unwrap());
            let (slot, start, len) = (n(0), n(4) as usize, n(8) as usize);
            if slot == 0 {
                break;
            }
            slots.push((slot, start, len));
            pos += 12;
        }
        slots.sort_by_key(|s| s.0);
        slots.iter().find_map(|(_, start, len)| {
            let chunk = bytes.get(*start..start.checked_add(*len)?)?;
            pickle::loads(&inflate(chunk)?).ok()
        })?
    } else {
        // Very old games: the whole file is one compressed pickle.
        pickle::loads(&inflate(bytes)?).ok()?
    };
    // (data, statements)
    Some(tree.items().get(1)?.items())
}

/// Statements nested deeper than this are left out. Python refuses more than 100 levels.
const MAX_DEPTH: usize = 100;
/// Most statements written for one script.
const MAX_STATEMENTS: usize = 2_000_000;

/// The script text being rebuilt. A statement tree can contain itself, or one block in many
/// places, so both its depth and its size are limited.
#[derive(Default)]
struct Source {
    text: String,
    depth: usize,
    statements: usize,
}

impl Source {
    /// Count `more` statements. False once the script is implausibly large.
    fn has_room(&mut self, more: usize) -> bool {
        self.statements = self.statements.saturating_add(more);
        self.statements <= MAX_STATEMENTS && self.text.len() as u64 <= MAX_DECOMPRESSED
    }
}

fn quote(text: &str) -> String {
    let mut s = String::with_capacity(text.len() + 2);
    s.push('"');
    for c in text.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '"' => s.push_str("\\\""),
            '\n' => s.push_str("\\n"),
            _ => s.push(c),
        }
    }
    s.push('"');
    s
}

fn line(out: &mut Source, indent: usize, text: &str) {
    for _ in 0..indent {
        out.text.push_str("    ");
    }
    out.text.push_str(text);
    out.text.push('\n');
}

/// Source text of a `PyCode` (its state tuple holds the source second) or a `PyExpr`.
fn code_text(v: &Value) -> Option<String> {
    if let Some(t) = v.text() {
        return Some(t);
    }
    if let Value::Object(o) = v {
        if let Some(Value::Tuple(parts)) = o.borrow().state() {
            return parts.get(1).and_then(|p| p.text());
        }
    }
    None
}

fn label_name(node: &Value) -> Option<String> {
    node.attr("_name").or_else(|| node.attr("name")).and_then(|n| n.text())
}

fn emit_block(nodes: &[Value], indent: usize, out: &mut Source) {
    if !out.has_room(nodes.len()) {
        return;
    }
    let start = out.text.len();
    let mut i = 0;
    while i < nodes.len() {
        let node = &nodes[i];
        let class = node.class_name().unwrap_or_default();
        // A question asked just before a menu belongs inside it as the caption.
        if matches!(class.as_str(), "Say" | "TranslateSay")
            && nodes.get(i + 1).and_then(|n| n.class_name()).as_deref() == Some("Menu")
            && node.attr("interact").map(|v| matches!(v, Value::Bool(false))).unwrap_or(false)
        {
            if out.depth < MAX_DEPTH {
                out.depth += 1;
                emit_menu(&nodes[i + 1], Some(node), indent, out);
                out.depth -= 1;
            }
            i += 2;
            continue;
        }
        emit_node(node, &class, indent, out);
        i += 1;
    }
    if out.text.len() == start && indent > 0 {
        line(out, indent, "pass");
    }
}

fn emit_say(node: &Value, indent: usize, out: &mut Source) {
    let Some(what) = node.attr("what").and_then(|w| w.text()) else { return };
    match node.attr("who").and_then(|w| w.text()).filter(|w| !w.is_empty()) {
        Some(who) => line(out, indent, &format!("{who} {}", quote(&what))),
        None => line(out, indent, &quote(&what)),
    }
}

fn emit_menu(node: &Value, caption: Option<&Value>, indent: usize, out: &mut Source) {
    line(out, indent, "menu:");
    if let Some(say) = caption {
        emit_say(say, indent + 1, out);
    }
    let items = node.attr("items").map(|v| v.items()).unwrap_or_default();
    if items.is_empty() {
        line(out, indent + 1, "pass");
    }
    if !out.has_room(items.len()) {
        return;
    }
    for item in items {
        let parts = item.items();
        let text = parts.first().and_then(|t| t.text()).unwrap_or_default();
        let cond = parts.get(1).and_then(code_text).unwrap_or_else(|| "True".into());
        match parts.get(2) {
            Some(block) if !block.is_none() => {
                let guard = if cond.trim() == "True" { String::new() } else { format!(" if {cond}") };
                line(out, indent + 1, &format!("{}{guard}:", quote(&text)));
                emit_block(&block.items(), indent + 2, out);
            }
            _ => line(out, indent + 1, &quote(&text)),
        }
    }
}

fn emit_python(code: &str, indent: usize, out: &mut Source, header: &str) {
    let code = code.trim_matches('\n');
    if !code.contains('\n') && header == "python:" {
        line(out, indent, &format!("$ {}", code.trim()));
        return;
    }
    line(out, indent, header);
    // Keep the code's own indentation under the block.
    let base = code.lines().filter(|l| !l.trim().is_empty()).map(|l| l.len() - l.trim_start().len()).min().unwrap_or(0);
    for l in code.lines().filter(|l| !l.trim().is_empty()) {
        line(out, indent + 1, &l[base.min(l.len() - l.trim_start().len())..]);
    }
}

// A compiled custom statement keeps its source children as
// (filename, line number, text, nested block). Only reconstruct image declarations.
fn emit_layer_block(block: &Value, indent: usize, out: &mut Source) {
    let rows = block.items();
    if indent > 16 || !out.has_room(rows.len()) { return; }
    for row in rows {
        let fields = row.items();
        if let Some(text) = fields.get(2).and_then(Value::as_str) {
            line(out, indent, text.trim());
            if let Some(children) = fields.get(3) {
                emit_layer_block(children, indent + 1, out);
            }
        }
    }
}

fn emit_node(node: &Value, class: &str, indent: usize, out: &mut Source) {
    if out.depth == MAX_DEPTH || !out.has_room(1) {
        return;
    }
    out.depth += 1;
    emit_statement(node, class, indent, out);
    out.depth -= 1;
}

fn emit_statement(node: &Value, class: &str, indent: usize, out: &mut Source) {
    match class {
        "Label" => {
            if let Some(name) = label_name(node) {
                line(out, indent, &format!("label {name}:"));
                emit_block(&node.attr("block").map(|b| b.items()).unwrap_or_default(), indent + 1, out);
            }
        }
        "Say" | "TranslateSay" => emit_say(node, indent, out),
        "Menu" => emit_menu(node, None, indent, out),
        "Jump" => {
            if let Some(t) = node.attr("target").and_then(|t| t.text()) {
                let expr = node.attr("expression").map(|e| matches!(e, Value::Bool(true))).unwrap_or(false);
                line(out, indent, &if expr { format!("jump expression {t}") } else { format!("jump {t}") });
            }
        }
        "Call" => {
            if let Some(t) = node.attr("label").and_then(|t| t.text()) {
                let expr = node.attr("expression").map(|e| matches!(e, Value::Bool(true))).unwrap_or(false);
                line(out, indent, &if expr { format!("call expression {t}") } else { format!("call {t}") });
            }
        }
        "Return" => line(out, indent, "return"),
        "Pass" => line(out, indent, "pass"),
        "If" => {
            let entries = node.attr("entries").map(|e| e.items()).unwrap_or_default();
            if !out.has_room(entries.len()) {
                return;
            }
            for (n, entry) in entries.iter().enumerate() {
                let parts = entry.items();
                let cond = parts.first().and_then(code_text).unwrap_or_else(|| "True".into());
                let head = if n == 0 {
                    format!("if {cond}:")
                } else if cond.trim() == "True" && n == entries.len() - 1 {
                    "else:".to_string()
                } else {
                    format!("elif {cond}:")
                };
                line(out, indent, &head);
                emit_block(&parts.get(1).map(|b| b.items()).unwrap_or_default(), indent + 1, out);
            }
        }
        "While" => {
            let cond = node.attr("condition").as_ref().and_then(code_text).unwrap_or_else(|| "True".into());
            line(out, indent, &format!("while {cond}:"));
            emit_block(&node.attr("block").map(|b| b.items()).unwrap_or_default(), indent + 1, out);
        }
        "Python" | "EarlyPython" => {
            if let Some(code) = node.attr("code").as_ref().and_then(code_text) {
                emit_python(&code, indent, out, "python:");
            }
        }
        "Image" | "Show" => {
            let name = if class == "Image" {
                node.attr("imgname")
            } else {
                node.attr("imspec").and_then(|spec| spec.items().into_iter().next())
            };
            if let Some(parts) = name.map(|n| n.items()).filter(|parts| !parts.is_empty()) {
                if let Some(words) = parts.iter().map(Value::as_str).collect::<Option<Vec<_>>>() {
                    let tag = words.join(" ");
                    if class == "Show" {
                        line(out, indent, &format!("show {tag}"));
                    } else if let Some(code) = node.attr("code").as_ref().and_then(code_text) {
                        line(out, indent, &format!("image {tag} = {}", code.trim()));
                    }
                }
            }
        }
        "Define" | "Default" => {
            let var = node.attr("varname").and_then(|v| v.text());
            let code = node.attr("code").as_ref().and_then(code_text);
            if let (Some(var), Some(code)) = (var, code) {
                let kw = if class == "Define" { "define" } else { "default" };
                let var = match node.attr("store").and_then(|store| store.text()) {
                    Some(store) if store.starts_with("store.") => format!("{}.{}", &store[6..], var),
                    _ => var,
                };
                line(out, indent, &format!("{kw} {var} = {}", code.trim()));
            }
        }
        // `init` / `translate None` blocks: their contents count as if written in place.
        "Init" => {
            let block = node.attr("block").map(|b| b.items()).unwrap_or_default();
            if !out.has_room(block.len()) {
                return;
            }
            for child in &block {
                let c = child.class_name().unwrap_or_default();
                if c == "Python" {
                    if let Some(code) = child.attr("code").as_ref().and_then(code_text) {
                        emit_python(&code, indent, out, "init python:");
                    }
                } else {
                    emit_node(child, &c, indent, out);
                }
            }
        }
        "Translate" => {
            if node.attr("language").map(|l| l.is_none()).unwrap_or(true) {
                for child in node.attr("block").map(|b| b.items()).unwrap_or_default() {
                    let c = child.class_name().unwrap_or_default();
                    emit_node(&child, &c, indent, out);
                }
            }
        }
        // Custom and simple statements (`play music …`, `nvl clear`) keep their own text.
        "UserStatement" => {
            if let Some(text) = node.attr("line").and_then(|l| l.text()) {
                line(out, indent, text.trim());
                if text.trim().starts_with("layeredimage ") {
                    if let Some(block) = node.attr("block") {
                        emit_layer_block(&block, indent + 1, out);
                    }
                }
            }
        }
        _ => {}
    }
}

/// `.rpy` and `.rpyc` entries in a Ren'Py archive, as (path inside the archive, bytes).
pub fn rpa_scripts(files: &GameFiles, path: &Path) -> Vec<(String, Vec<u8>)> {
    let Some(index) = rpa_index(files, path) else { return Vec::new() };
    let Ok(mut file) = files.open(path) else { return Vec::new() };
    let mut out = Vec::new();
    for entry in index.entries {
        let lower = entry.name.to_lowercase();
        if !(lower.ends_with(".rpy") || lower.ends_with(".rpyc")) || is_skipped_script(&lower) {
            continue;
        }
        if let Some(bytes) = read_entry(&mut file, index.size, &entry) {
            out.push((entry.name, bytes));
        }
    }
    out
}

/// One file inside a Ren'Py archive: its path and the (offset, length, prefix) pieces,
/// already de-obfuscated.
#[derive(Debug, Clone)]
pub struct RpaEntry {
    pub name: String,
    pieces: Vec<(u64, u64, Vec<u8>)>,
}

impl RpaEntry {
    pub fn total_size(&self) -> u64 {
        self.pieces.iter().fold(0u64, |acc, (_, len, prefix)| {
            acc.saturating_add(*len).saturating_add(prefix.len() as u64)
        })
    }

    pub fn read_from(&self, file: &mut File, archive_size: u64, max_bytes: u64) -> Option<Vec<u8>> {
        let total = self.total_size();
        if total > max_bytes {
            return None;
        }
        let in_bounds = self
            .pieces
            .iter()
            .all(|(off, len, _)| off.checked_add(*len).is_some_and(|end| end <= archive_size));
        if !in_bounds {
            return None;
        }
        let mut bytes = Vec::with_capacity(total as usize);
        for (off, len, prefix) in &self.pieces {
            bytes.extend_from_slice(prefix);
            if *len == 0 {
                continue;
            }
            file.seek(SeekFrom::Start(*off)).ok()?;
            let mut chunk = vec![0u8; *len as usize];
            file.read_exact(&mut chunk).ok()?;
            bytes.extend_from_slice(&chunk);
        }
        (!bytes.is_empty()).then_some(bytes)
    }
}

pub struct RpaIndex {
    pub entries: Vec<RpaEntry>,
    pub(super) size: u64,
}

/// The file list of a Ren'Py archive (RPA-2.0 / 3.0 / 3.2), without reading any file data.
pub fn rpa_index(files: &GameFiles, path: &Path) -> Option<RpaIndex> {
    let mut file = files.open(path).ok()?;
    let mut header = [0u8; 256];
    let n = file.read(&mut header).ok()?;
    let head = String::from_utf8_lossy(&header[..n]);
    let first = head.lines().next()?;
    let mut fields = first.split_whitespace();
    let (index_at, key) = match fields.next()? {
        "RPA-3.0" => {
            let at = u64::from_str_radix(fields.next()?, 16).ok()?;
            let mut key = 0u64;
            let mut any = false;
            for part in fields {
                if let Ok(k) = u64::from_str_radix(part, 16) {
                    key ^= k;
                    any = true;
                }
            }
            if !any {
                return None;
            }
            (at, key)
        }
        // RPA-3.2 inserts an extra field before the key: `RPA-3.2 <offset> <unused> <key>`.
        "RPA-3.2" => {
            let at = u64::from_str_radix(fields.next()?, 16).ok()?;
            let _unused = fields.next()?;
            let key = u64::from_str_radix(fields.next()?, 16).ok()?;
            (at, key)
        }
        "RPA-2.0" => (u64::from_str_radix(fields.next()?, 16).ok()?, 0),
        _ => return None,
    };
    let size = file.metadata().ok()?.len();
    if index_at >= size {
        return None;
    }
    file.seek(SeekFrom::Start(index_at)).ok()?;
    let mut packed = Vec::new();
    file.by_ref().take(MAX_DECOMPRESSED).read_to_end(&mut packed).ok()?;
    let index = pickle::loads(&inflate(&packed)?).ok()?;

    let mut entries = Vec::new();
    for (name, pieces_v) in index.entries() {
        let Some(name) = name.text() else { continue };
        let mut pieces = Vec::new();
        for piece in pieces_v.items() {
            let parts = piece.items();
            let (Some(off), Some(len)) = (parts.first().and_then(|v| v.as_int()), parts.get(1).and_then(|v| v.as_int()))
            else {
                continue;
            };
            // The prefix is raw bytes, written as `bytes` (Python 3) or a latin-1 `str` (Python 2).
            let prefix = match parts.get(2) {
                Some(Value::Bytes(prefix)) => prefix.clone(),
                Some(Value::Str(prefix)) => prefix.chars().map(|c| c as u32 as u8).collect(),
                _ => Vec::new(),
            };
            pieces.push(((off as u64) ^ key, (len as u64) ^ key, prefix));
        }
        if !pieces.is_empty() {
            entries.push(RpaEntry { name: name.replace('\\', "/"), pieces });
        }
    }
    Some(RpaIndex { entries, size })
}

/// Read one archived file. `None` if the archive is damaged or the file is implausibly large.
pub fn rpa_read(files: &GameFiles, path: &Path, entry: &RpaEntry) -> Option<Vec<u8>> {
    let mut file = files.open(path).ok()?;
    let size = file.metadata().ok()?.len();
    read_entry(&mut file, size, entry)
}

fn read_entry(file: &mut File, size: u64, entry: &RpaEntry) -> Option<Vec<u8>> {
    entry.read_from(file, size, MAX_DECOMPRESSED)
}

/// Returns `true` when the game ships any `.rpa` archive whose index cannot be read as a
/// standard RPA-2.0/3.0/3.2 archive (for example, encrypted or custom-packed archives).
pub fn has_protected_archives(game_path: &Path) -> bool {
    let files = GameFiles::title(game_path);
    for root in scan_roots(game_path) {
        for entry in files
            .walk(&root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(3))
            .filter_map(|e| e.ok())
            .filter(|e| e.file_type().is_file())
        {
            let path = entry.path();
            if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("rpa"))
                .unwrap_or(false)
                && rpa_index(&files, path).is_none()
            {
                return true;
            }
        }
    }
    false
}

/// Normalize archive / relative paths into safe relative components (no `..`).
pub(super) fn sanitize_rel(rel: &str) -> Option<PathBuf> {
    let rel = rel.replace('\\', "/");
    let mut out = PathBuf::new();
    for comp in Path::new(&rel).components() {
        if let Component::Normal(s) = comp {
            let s = s.to_string_lossy();
            if s.is_empty() || s == ".." || s.contains(['\0', ':']) {
                continue;
            }
            out.push(s.as_ref());
        }
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// Prefer scanning `game/` (where RPAs and assets live) when present under the install.
pub(super) fn scan_roots(game_path: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let files = GameFiles::title(game_path);
    let items = files.items(game_path);
    let game_dir = game_path.join("game");
    if files.is_dir(&game_dir) {
        roots.push(game_dir);
    }
    for item in &items {
        let p = item.path().join("game");
        if files.is_dir(&p) && !roots.contains(&p) {
            roots.push(p);
        }
    }
    // The title may itself be the app.
    for p in std::iter::once(game_path.to_path_buf()).chain(items.iter().map(|item| item.path())) {
        if p.extension().and_then(|x| x.to_str()) == Some("app") {
            let autorun = p.join("Contents").join("Resources").join("autorun").join("game");
            if files.is_dir(&autorun) && !roots.contains(&autorun) {
                roots.push(autorun);
            }
        }
    }
    if roots.is_empty() {
        roots.push(game_path.to_path_buf());
    }
    roots
}

/// Engine files and translations are not part of the story.
pub fn is_skipped_script(path_lower: &str) -> bool {
    let p = path_lower.replace('\\', "/");
    p.starts_with("tl/")
        || p.contains("/tl/")
        || p.starts_with("renpy/")
        || p.contains("renpy/common")
        || p.rsplit('/').next().is_some_and(|f| f.starts_with("00shelf_") || f.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    /// Adding `Title.app` itself must find what adding the folder it is in finds.
    #[test]
    fn a_mac_app_added_directly_is_scanned_like_its_folder() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("Title");
        let app = folder.join("Title.app");
        let game = app.join("Contents/Resources/autorun/game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("locked.rpa"), "not an archive VNCove can read").unwrap();

        assert_eq!(scan_roots(&folder), std::slice::from_ref(&game));
        assert_eq!(scan_roots(&app), [game]);
        assert!(has_protected_archives(&app));
    }

    /// A game could put a link inside its own app that leads to the reader's other files.
    #[cfg(unix)]
    #[test]
    fn a_link_inside_a_mac_app_added_directly_is_not_followed() {
        let temp = tempfile::tempdir().unwrap();
        let elsewhere = temp.path().join("elsewhere");
        let outside = elsewhere.join("Resources/autorun/game");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("locked.rpa"), "not an archive VNCove can read").unwrap();

        for (inside, target) in [("Contents", elsewhere.clone()), ("Contents/Resources/autorun", elsewhere.join("Resources/autorun"))] {
            let app = temp.path().join(inside.replace('/', "-")).join("Title.app");
            let link = app.join(inside);
            fs::create_dir_all(link.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(&target, &link).unwrap();
            // The link works, so only the refusal keeps what it leads to out.
            assert!(app.join("Contents/Resources/autorun/game/locked.rpa").is_file(), "{inside}");

            assert_eq!(scan_roots(&app), std::slice::from_ref(&app), "{inside}");
            assert!(!has_protected_archives(&app), "{inside}");
        }
    }

    /// The Question ships with the Ren'Py SDK as both `.rpy` and `.rpyc`. Rebuilding the
    /// compiled file must give the scanners the same labels, choices and lines as the original.
    /// `VNCOVE_RPYC_SAMPLE=/path/to/the_question/game cargo test rebuilt_matches -- --ignored`
    #[test]
    #[ignore]
    fn rebuilt_matches_the_original_script() {
        let Ok(dir) = std::env::var("VNCOVE_RPYC_SAMPLE") else { return };
        let dir = Path::new(&dir);
        let original = std::fs::read_to_string(dir.join("script.rpy")).unwrap();
        let rebuilt = rpyc_to_source(&std::fs::read(dir.join("script.rpyc")).unwrap()).expect("rebuilt");
        let pick = |s: &str, prefix: &str| -> Vec<String> {
            s.lines()
                .map(str::trim)
                .filter(|l| l.starts_with(prefix))
                .map(|l| l.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
                .collect()
        };
        // `return` is left out: the compiler adds one at the end of every file, which is how
        // Ren'Py behaves when a script runs off its end.
        for kw in ["label ", "jump ", "menu:", "call "] {
            assert_eq!(pick(&rebuilt, kw), pick(&original, kw), "{kw}");
        }
        let map_a = super::super::routes::map_from_sources(&[original], &[]).unwrap();
        let map_b = super::super::routes::map_from_sources(&[rebuilt], &[]).unwrap();
        assert_eq!(map_a.shape, map_b.shape);
        assert_eq!(map_a.stats, map_b.stats);
        let names = |m: &super::super::routes::RouteMap| m.routes.iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&map_a), names(&map_b));
    }

    #[test]
    fn rejects_what_is_not_a_compiled_script_and_quotes_safely() {
        assert!(rpyc_to_source(b"RENPY RPC2\x00\x00\x00\x00").is_none());
        assert!(rpyc_to_source(b"not a script").is_none());
        assert_eq!(quote("He said \"hi\"\nthen left"), "\"He said \\\"hi\\\"\\nthen left\"");
        assert!(is_skipped_script("tl/french/script.rpyc"));
        assert!(is_skipped_script("game/tl/None/common.rpy"));
        assert!(!is_skipped_script("scripts/vandrel/day10.rpyc"));
    }

    fn script(statements: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
        z.write_all(&[b"N](", statements, b"e\x86."].concat()).unwrap();
        z.finish().unwrap()
    }

    fn text(s: &str) -> Vec<u8> {
        [b"X".as_slice(), &(s.len() as u32).to_le_bytes(), s.as_bytes()].concat()
    }

    /// A statement kept under `key`, whose attributes may refer to it or to earlier ones.
    fn statement(class: &str, key: u8, attributes: &[(&str, Vec<u8>)]) -> Vec<u8> {
        let mut out = [format!("crenpy.ast\n{class}\n)").as_bytes(), b"\x81q", &[key], b"}"].concat();
        for (name, value) in attributes {
            out.extend([text(name), value.clone(), b"s".to_vec()].concat());
        }
        out.push(b'b');
        out
    }

    #[test]
    fn a_statement_inside_itself_does_not_hang_or_crash() {
        let itself = |key: u8| vec![b']', b'h', key, b'a'];
        for class in ["Label", "Init", "While", "Translate"] {
            let looped = statement(class, 1, &[("name", text("start")), ("block", itself(1))]);
            let after = statement("Label", 2, &[("name", text("after")), ("block", b"]".to_vec())]);
            let source = rpyc_to_source(&script(&[looped, after].concat())).unwrap_or_default();
            assert!(source.contains("label after:"), "{class}");
        }
    }

    #[test]
    fn a_small_script_cannot_expand_without_end() {
        // Each `If` runs the one before it twice, so written out there are 2^60 of them.
        let mut all = statement("Pass", 0, &[]);
        for key in 1..=60u8 {
            let branch = [b"N]h".as_slice(), &[key - 1], b"a\x86"].concat();
            let both = [b"](".as_slice(), &branch, &branch, b"e"].concat();
            all.extend(statement("If", key, &[("entries", both)]));
        }
        let source = rpyc_to_source(&script(&all)).unwrap_or_default();
        assert!(source.len() as u64 <= 2 * MAX_DECOMPRESSED);
    }

    #[test]
    fn detects_protected_or_unreadable_rpa_archives() {
        let tmp = tempfile::tempdir().unwrap();
        let game_dir = tmp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();

        // No archives yet -> false
        assert!(!has_protected_archives(tmp.path()));

        // Encrypted / non-standard RPA-3.0 index -> true
        let rpa = game_dir.join("archive.rpa");
        fs::write(&rpa, b"RPA-3.0 0000000000000022 42424242\n\xed\xba\xb4\x60encrypted_bytes").unwrap();
        assert!(has_protected_archives(tmp.path()));
    }
}

#[cfg(test)]
mod dump {
    /// `VNCOVE_DUMP_GAME=/path cargo test dump_game_source -- --ignored --nocapture > out.rpy`
    #[test]
    #[ignore]
    fn dump_game_source() {
        let Ok(dir) = std::env::var("VNCOVE_DUMP_GAME") else { return };
        let (_, scripts) = crate::cores::renpy::characters::read_story_scripts(std::path::Path::new(&dir));
        for s in scripts {
            println!("#### FILE\n{s}");
        }
    }
}

#[cfg(test)]
mod other_scanners {
    /// `VNCOVE_DUMP_GAME=/path cargo test --release compiled_game_other_scanners -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn compiled_game_other_scanners() {
        let Ok(dir) = std::env::var("VNCOVE_DUMP_GAME") else { return };
        let path = std::path::Path::new(&dir);
        let cast = crate::cores::renpy::characters::extract_characters(path, "probe");
        let mut names: Vec<String> = cast.iter().filter(|c| c.role != "side").map(|c| c.name.clone()).collect();
        names.truncate(12);
        println!("cast {} (main: {:?})", cast.len(), names);
        let est = crate::cores::renpy::length::estimate_script_length(path);
        println!("length {:?}", est.map(|e| (e.word_count, e.minutes)));
    }
}
