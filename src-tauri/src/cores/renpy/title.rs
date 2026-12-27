//! Ren'Py title / version discovery from script metadata.

use std::io::Read;
use std::path::Path;
use flate2::read::ZlibDecoder;

use crate::game_files::GameFiles;

/// Title candidates from `config.name` / options.rpy etc.
pub fn discover_titles(path: &Path) -> Vec<(i32, String)> {
    renpy_config_names(path)
}

pub fn discover_version(path: &Path) -> Option<String> {
    let files = GameFiles::title(path);
    for root in renpy_game_roots(path) {
        for file_name in ["options.rpy", "gui.rpy", "00options.rpy"] {
            let p = root.join(file_name);
            if let Ok(text) = files.read_to_string(&p) {
                if let Some(v) = parse_config_version(&text) {
                    return Some(v);
                }
            }
        }
        // Inspect compiled .rpyc files when loose .rpy is absent
        for file_name in ["options.rpyc", "gui.rpyc", "00options.rpyc"] {
            let p = root.join(file_name);
            if let Ok(bytes) = files.read(&p) {
                if let Some(v) = parse_rpyc_config_version(&bytes) {
                    return Some(v);
                }
            }
        }
        for entry in files
            .walk(&root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(2))
            .filter_map(|e| e.ok())
            .take(30)
        {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("rpy") {
                continue;
            }
            if let Ok(text) = files.read_to_string(p) {
                if text.len() > 80_000 {
                    continue;
                }
                if let Some(v) = parse_config_version(&text) {
                    return Some(v);
                }
            }
        }
    }
    None
}

use crate::scanner::title_extract::clean_title_value;

/// Parse Ren'Py `config.name` from options.rpy / gui.rpy / script headers.
fn renpy_config_names(game_path: &Path) -> Vec<(i32, String)> {
    let mut found = Vec::new();
    let files = GameFiles::title(game_path);
    for root in renpy_game_roots(game_path) {
        for file_name in ["options.rpy", "gui.rpy", "00options.rpy"] {
            let p = root.join(file_name);
            if let Ok(text) = files.read_to_string(&p) {
                for t in parse_config_name(&text) {
                    found.push((100, t));
                }
            }
        }
        for file_name in ["options.rpyc", "gui.rpyc", "00options.rpyc"] {
            let p = root.join(file_name);
            if let Ok(bytes) = files.read(&p) {
                if let Some(t) = parse_rpyc_config_name(&bytes) {
                    found.push((95, t));
                }
            }
        }
        for entry in files
            .walk(&root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(2))
            .filter_map(|e| e.ok())
            .take(40)
        {
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()) != Some("rpy") {
                continue;
            }
            if let Ok(text) = files.read_to_string(p) {
                if text.len() > 80_000 {
                    continue;
                }
                for t in parse_config_name(&text) {
                    found.push((95, t));
                }
            }
        }
    }
    found
}

pub(crate) use super::project::game_folders as renpy_game_roots;

/// Extract config.name / window title-like assigns from Ren'Py source text.
pub(crate) fn parse_config_name(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut build_names = Vec::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some(rest) = strip_config_name_lhs(line) {
            if let Some(val) = parse_py_string_expr(rest) {
                if line.contains("build.name") {
                    build_names.push(val);
                } else {
                    out.push(val);
                }
            }
        }
        if let Some(idx) = line.find("window_title") {
            let rest = &line[idx + "window_title".len()..];
            if let Some(eq) = rest.find('=') {
                if let Some(val) = parse_py_string_expr(rest[eq + 1..].trim()) {
                    out.push(val);
                }
            }
        }
    }
    if out.is_empty() { build_names } else { out }
}

fn strip_config_name_lhs(line: &str) -> Option<&str> {
    let line = line
        .trim_start_matches("define")
        .trim_start_matches("default")
        .trim_start();
    let markers = ["config.name", "build.name"];
    for m in markers {
        if let Some(pos) = line.find(m) {
            let after = line[pos + m.len()..].trim_start();
            if let Some(eq) = after.strip_prefix('=') {
                return Some(eq.trim());
            }
        }
    }
    None
}

/// Parse `"..."`, `'...'`, `_("...")`, `__("...")`.
fn parse_py_string_expr(expr: &str) -> Option<String> {
    let expr = expr.trim().trim_end_matches(',').trim();
    let expr = expr
        .strip_prefix("__(")
        .or_else(|| expr.strip_prefix("_("))
        .map(|s| s.trim_end_matches(')').trim())
        .unwrap_or(expr);

    let bytes = expr.as_bytes();
    if bytes.len() < 2 {
        return None;
    }
    let quote = bytes[0] as char;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let mut out = String::new();
    let mut chars = expr[1..].chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(n) = chars.next() {
                out.push(match n {
                    'n' => '\n',
                    't' => '\t',
                    other => other,
                });
            }
        } else if c == quote {
            break;
        } else {
            out.push(c);
        }
    }
    let out = clean_title_value(&out);
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

pub(crate) fn parse_config_version(text: &str) -> Option<String> {
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('#') {
            continue;
        }
        let line = line
            .trim_start_matches("define")
            .trim_start_matches("default")
            .trim_start();
        if let Some(pos) = line.find("config.version") {
            let after = line[pos + "config.version".len()..].trim_start();
            if let Some(eq) = after.strip_prefix('=') {
                if let Some(val) = parse_py_string_expr(eq.trim()) {
                    return Some(val);
                }
                let t = eq.trim().trim_end_matches(',').trim();
                if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    return Some(t.to_string());
                }
            }
        }
    }
    None
}

/// How much of a compiled options script is searched. They are a few hundred KB at most.
const MAX_OPTIONS: u64 = 16 * 1024 * 1024;

/// Decompresses slot streams in a Ren'Py `.rpyc` file to find `config.name` / `build.name`.
pub(crate) fn parse_rpyc_config_name(bytes: &[u8]) -> Option<String> {
    const MAGIC: &[u8] = b"RENPY RPC-2";
    if bytes.len() < MAGIC.len() + 12 || &bytes[..MAGIC.len()] != MAGIC {
        return None;
    }
    let mut offset = MAGIC.len();
    while offset + 12 <= bytes.len() {
        let slot = u32::from_be_bytes(bytes[offset..offset + 4].try_into().ok()?);
        let start = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let length = u32::from_be_bytes(bytes[offset + 8..offset + 12].try_into().ok()?) as usize;
        offset += 12;
        if slot == 0 {
            break;
        }
        if start + length <= bytes.len() {
            let chunk = &bytes[start..start + length];
            let mut decompressed = Vec::new();
            if ZlibDecoder::new(chunk).take(MAX_OPTIONS).read_to_end(&mut decompressed).is_ok() {
                for marker in [b"config.name".as_slice(), b"build.name".as_slice()] {
                    if let Some(name) = extract_string_near_marker(&decompressed, marker) {
                        return Some(name);
                    }
                }
            }
        }
    }
    None
}

fn extract_string_near_marker(bytes: &[u8], marker: &[u8]) -> Option<String> {
    let pos = bytes.windows(marker.len()).position(|w| w == marker)?;
    let window = &bytes[pos + marker.len()..std::cmp::min(pos + marker.len() + 240, bytes.len())];
    let text = String::from_utf8_lossy(window);
    for (idx, ch) in text.char_indices() {
        if ch == '"' || ch == '\'' {
            if let Some(val) = parse_py_string_expr(&text[idx..]) {
                if val.len() >= 2 && val.len() <= 120 && val.chars().any(|c| c.is_alphabetic()) {
                    return Some(val);
                }
            }
        }
    }
    None
}

/// Decompresses slot streams in a Ren'Py `.rpyc` file to find `config.version`.
pub fn parse_rpyc_config_version(bytes: &[u8]) -> Option<String> {
    const MAGIC: &[u8] = b"RENPY RPC-2";
    if bytes.len() < MAGIC.len() + 12 || &bytes[..MAGIC.len()] != MAGIC {
        return None;
    }
    let mut offset = MAGIC.len();
    while offset + 12 <= bytes.len() {
        let slot = u32::from_be_bytes(bytes[offset..offset + 4].try_into().ok()?);
        let start = u32::from_be_bytes(bytes[offset + 4..offset + 8].try_into().ok()?) as usize;
        let length = u32::from_be_bytes(bytes[offset + 8..offset + 12].try_into().ok()?) as usize;
        offset += 12;
        if slot == 0 {
            break;
        }
        if start + length <= bytes.len() {
            let chunk = &bytes[start..start + length];
            let mut decompressed = Vec::new();
            if ZlibDecoder::new(chunk).take(MAX_OPTIONS).read_to_end(&mut decompressed).is_ok() {
                if let Some(v) = extract_version_near_marker(&decompressed, b"config.version") {
                    return Some(v);
                }
            }
        }
    }
    None
}

fn extract_version_near_marker(bytes: &[u8], marker: &[u8]) -> Option<String> {
    let pos = bytes.windows(marker.len()).position(|w| w == marker)?;
    let window = &bytes[pos + marker.len()..std::cmp::min(pos + marker.len() + 250, bytes.len())];

    let mut cur = String::new();
    for &b in window {
        if b.is_ascii_alphanumeric() || b == b'.' || b == b'-' {
            cur.push(b as char);
        } else {
            if let Some(v) = validate_rpyc_version_token(&cur) {
                return Some(v);
            }
            cur.clear();
        }
    }
    validate_rpyc_version_token(&cur)
}

fn validate_rpyc_version_token(s: &str) -> Option<String> {
    let trimmed = s.trim().trim_start_matches(['v', 'V']).trim();
    if trimmed.is_empty() {
        return None;
    }
    let first = trimmed.chars().next()?;
    if !first.is_ascii_digit() {
        return None;
    }
    let parts: Vec<&str> = trimmed.split('.').collect();
    if (2..=4).contains(&parts.len()) && parts[0].parse::<u32>().is_ok() {
        return Some(trimmed.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_config_name_variants() {
        let src = r#"
# comment
define config.name = _("Afterschool Astronomy")
define config.version = "1.2"
config.name = "Other"
"#;
        let names = parse_config_name(src);
        assert!(names.iter().any(|n| n == "Afterschool Astronomy"));
    }

    #[test]
    fn parses_rpyc_config_version_mock() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let payload = b"stuff config.version = '4.9.1' more stuff";
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(payload).unwrap();
        let compressed = enc.finish().unwrap();

        let mut rpyc = Vec::new();
        rpyc.extend_from_slice(b"RENPY RPC-2");
        // slot 1: slot=1, start=35, length=compressed.len()
        rpyc.extend_from_slice(&1u32.to_be_bytes());
        rpyc.extend_from_slice(&35u32.to_be_bytes());
        rpyc.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
        // slot 0 terminator
        rpyc.extend_from_slice(&0u32.to_be_bytes());
        rpyc.extend_from_slice(&0u32.to_be_bytes());
        rpyc.extend_from_slice(&0u32.to_be_bytes());
        rpyc.extend_from_slice(&compressed);

        let ver = parse_rpyc_config_version(&rpyc);
        assert_eq!(ver, Some("4.9.1".into()));
    }

    #[test]
    fn parses_rpyc_config_name_mock() {
        use flate2::write::ZlibEncoder;
        use flate2::Compression;
        use std::io::Write;

        let payload = b"stuff config.name = _(\"Copper Kettle Days\") more stuff";
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(payload).unwrap();
        let compressed = enc.finish().unwrap();

        let mut rpyc = Vec::new();
        rpyc.extend_from_slice(b"RENPY RPC-2");
        rpyc.extend_from_slice(&1u32.to_be_bytes());
        rpyc.extend_from_slice(&35u32.to_be_bytes());
        rpyc.extend_from_slice(&(compressed.len() as u32).to_be_bytes());
        rpyc.extend_from_slice(&0u32.to_be_bytes());
        rpyc.extend_from_slice(&0u32.to_be_bytes());
        rpyc.extend_from_slice(&0u32.to_be_bytes());
        rpyc.extend_from_slice(&compressed);

        assert_eq!(parse_rpyc_config_name(&rpyc), Some("Copper Kettle Days".into()));
    }
}
