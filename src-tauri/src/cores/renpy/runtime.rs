//! Ren'Py host SDK matching (Spark-style version selection).
//!
//! Given a detected Ren'Py version and a list of registered SDKs,
//! pick the best runtime to rehost a Windows-only game natively.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::cores::RuntimeInfo;
use crate::game_files::GameFiles;

/// The version of Ren'Py a title was made with.
///
/// The engine that comes with the game says so in `renpy/vc_version.py`, and that wins: it is what
/// the game really runs on. In 8.0 and the older 7 releases that file holds only a build number.
/// Then `game/script_version.txt` counts, which Ren'Py writes when it builds the game.
/// Both are read as text from an untrusted game, and nothing in them is run.
pub(crate) fn discover_sdk_version(install: &Path) -> Option<String> {
    let project = super::project::find_project_root(install).ok();
    let mut roots = vec![install];
    if let Some(project) = project.as_deref() {
        roots.push(project);
        if let Some(resources) = project.parent() {
            roots.push(resources);
        }
    }
    let files = GameFiles::title(install);
    let engine = |root: &&Path| engine_version(&read_small(&files, &root.join("renpy/vc_version.py"), 4096)?);
    let script = |root: &&Path| script_version(&read_small(&files, &root.join("game/script_version.txt"), 64)?);
    roots.iter().find_map(engine).or_else(|| roots.iter().find_map(script))
}

/// The version of Ren'Py in an SDK's folder, such as `8.3.7`. Up to 8.0 it is only in
/// `renpy/__init__.py`, as `version_tuple = (7, 4, 2, vc_version)`. 7.6.0 and 8.1.0 have it there
/// too, as `VersionTuple(8, 1, 0, vc_version)`.
pub(crate) fn sdk_version(sdk: &Path) -> Option<String> {
    let files = GameFiles::title(sdk);
    if let Some(version) = read_small(&files, &sdk.join("renpy/vc_version.py"), 4096).and_then(|text| engine_version(&text)) {
        return Some(without_build(&version));
    }
    let init = read_small(&files, &sdk.join("renpy/__init__.py"), 256 * 1024)?;
    let mut versions = init.lines().filter_map(|line| {
        let (name, value) = line.split_once('=')?;
        let value = value.trim();
        let numbers = value.strip_prefix("VersionTuple").unwrap_or(value).strip_suffix(", vc_version)")?;
        (name.trim() == "version_tuple").then(|| script_version(&format!("{numbers})")))?
    });
    // One file served 7.5 and 8.0, and another 7.6.0 and 8.1.0, first with the version for Python 2, then the one for Python 3.
    let is_python_3 = files.items(&sdk.join("lib")).iter().any(|item| item.name().starts_with("py3"));
    if is_python_3 { versions.next_back() } else { versions.next() }
}

/// `8.3.7` of `8.3.7.25031702`, as Ren'Py's releases are known.
pub(crate) fn without_build(version: &str) -> String {
    version.split('.').take(3).collect::<Vec<_>>().join(".")
}

/// The whole text of a title's file, unless it is longer than `limit` bytes.
fn read_small(files: &GameFiles, path: &Path, limit: u64) -> Option<String> {
    let mut text = String::new();
    files.open(path).ok()?.take(limit + 1).read_to_string(&mut text).ok()?;
    (text.len() as u64 <= limit).then_some(text)
}

/// From `version = '8.3.4.24120703'`, or `u'…'` as Ren'Py 7 writes it.
fn engine_version(metadata: &str) -> Option<String> {
    metadata.lines().find_map(|line| {
        let (name, value) = line.split_once('=')?;
        let value = value.trim();
        let version = value.strip_prefix('u').unwrap_or(value).trim_matches(['\'', '"']);
        (name.trim() == "version" && version.contains('.') && version.split('.').all(|part| is_number(part, 9)))
            .then(|| version.to_owned())
    })
}

/// From `(7, 3, 5)`.
fn script_version(text: &str) -> Option<String> {
    let parts: Vec<&str> = text.trim().strip_prefix('(')?.strip_suffix(')')?.split(',').map(str::trim).collect();
    ((2..=4).contains(&parts.len()) && parts.iter().all(|part| is_number(part, 4))).then(|| parts.join("."))
}

fn is_number(text: &str, digits: usize) -> bool {
    (1..=digits).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// Pick the registered SDK for the given game version: the same major.minor version, or else the
/// closest minor version of the same major one. Never another major version: Ren'Py 7 runs a
/// game's Python 2 code and Ren'Py 8 runs Python 3, so the game would crash. Never an older one
/// than the title was last played on either, because that can't load the saves made since.
pub fn match_runtime(detected_version: Option<&str>, last_played_on: Option<&str>, registered: &[RuntimeInfo]) -> Option<PathBuf> {
    let (major, minor) = parse_version_parts(detected_version?)?;
    // One of another series was the reader's own choice, and says nothing about this series.
    let oldest = last_played_on.filter(|last| parse_version_parts(last).is_some_and(|last| last.0 == major)).map(release);
    registered
        .iter()
        .filter_map(|sdk| Some((sdk, parse_version_parts(sdk.version.as_deref()?)?)))
        .filter(|(_, version)| version.0 == major)
        .filter(|(sdk, _)| oldest.is_none_or(|oldest| sdk.version.as_deref().is_some_and(|version| release(version) >= oldest)))
        // The first of equals, which is the newest as the SDKs are listed.
        .min_by_key(|(_, version)| version.1.abs_diff(minor))
        .map(|(sdk, _)| sdk.path.clone())
}

/// `[7, 8, 3]` of `7.8.3`, to compare two releases.
fn release(version: &str) -> [u32; 3] {
    let mut numbers = version.trim_start_matches(|c: char| !c.is_ascii_digit()).split('.').map(|part| part.parse().unwrap_or(0));
    std::array::from_fn(|_| numbers.next().unwrap_or(0))
}

/// Extract `(major, minor)` from a version string like `"8.2.1"` or `"7.5"`.
fn parse_version_parts(v: &str) -> Option<(u32, u32)> {
    let cleaned = v.trim();
    // Strip leading "renpy-" or "Ren'Py " prefixes
    let stripped = cleaned
        .strip_prefix("renpy-")
        .or_else(|| cleaned.strip_prefix("Ren'Py "))
        .unwrap_or(cleaned);
    let mut parts = stripped.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    Some((major, minor))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cores::RuntimeInfo;

    fn sdk(id: &str, version: &str) -> RuntimeInfo {
        RuntimeInfo {
            id: id.into(),
            label: id.into(),
            path: PathBuf::from(format!("/sdks/{id}")),
            version: Some(version.into()),
        }
    }

    #[test]
    fn exact_match() {
        let sdks = vec![sdk("a", "7.5.0"), sdk("b", "8.2.1")];
        let result = match_runtime(Some("8.2.1"), None, &sdks);
        assert_eq!(result, Some(PathBuf::from("/sdks/b")));
    }

    #[test]
    fn closest_minor() {
        let sdks = vec![sdk("a", "8.0.0"), sdk("b", "8.3.0")];
        let result = match_runtime(Some("8.2.0"), None, &sdks);
        assert_eq!(result, Some(PathBuf::from("/sdks/b")));
    }

    #[test]
    fn another_series_is_never_picked() {
        // Ren'Py 7 runs a game's Python 2 code, and 8 runs Python 3.
        assert_eq!(match_runtime(Some("8.2.0"), None, &[sdk("a", "7.5.0")]), None);
        assert_eq!(match_runtime(Some("7.3.5"), None, &[sdk("a", "8.5.3"), sdk("b", "8.0.1")]), None);
        let both = [sdk("a", "8.5.3"), sdk("b", "7.8.3")];
        assert_eq!(match_runtime(Some("7.3.5"), None, &both), Some(PathBuf::from("/sdks/b")));
    }

    /// A save made on a newer version doesn't load in an older one.
    #[test]
    fn a_title_never_moves_to_an_older_sdk_by_itself() {
        let sdks = [sdk("new", "7.8.3"), sdk("old", "7.4.2")];
        let after = |last: Option<&str>, sdks: &[RuntimeInfo]| match_runtime(Some("7.4.2"), last, sdks);
        let path = |id: &str| Some(PathBuf::from(format!("/sdks/{id}")));
        assert_eq!(after(None, &sdks), path("old"));
        assert_eq!(after(Some("7.4.2"), &sdks), path("old"));
        assert_eq!(after(Some("7.8.3"), &sdks), path("new"));
        assert_eq!(after(Some("7.8.3"), &sdks[1..]), None);
        assert_eq!(after(Some("7.8.3"), &[sdk("patch", "7.8.1")]), None);
        assert_eq!(after(Some("7.5"), &sdks), path("new"));
        // The reader pinned one of another series and took the pin back.
        assert_eq!(after(Some("8.5.3"), &sdks), path("old"));
    }

    #[test]
    fn no_version_detected() {
        let sdks = vec![sdk("a", "8.0.0")];
        assert_eq!(match_runtime(None, None, &sdks), None);
    }

    #[test]
    fn empty_sdks() {
        assert_eq!(match_runtime(Some("8.0.0"), None, &[]), None);
    }

    /// A title's folder with these files.
    fn title(files: &[(&str, &str)]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("game")).unwrap();
        for (file, text) in files {
            let path = dir.path().join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        dir
    }

    fn found(files: &[(&str, &str)]) -> Option<String> {
        discover_sdk_version(title(files).path())
    }

    #[test]
    fn older_builds_name_their_version_beside_the_script() {
        // What Ren'Py 7.3.5, 7.4.2 and 8.0.1 write into a game they build.
        for (engine, script, version) in [
            ("vc_version = 606", "(7, 3, 5)", "7.3.5"),
            ("vc_version = 1292\n", "(7, 4, 2)\n", "7.4.2"),
            ("vc_version = 22070801\nofficial = True\nnightly = False\n", "(8, 0, 1)", "8.0.1"),
        ] {
            let files = [("renpy/vc_version.py", engine), ("game/script_version.txt", script)];
            assert_eq!(found(&files).as_deref(), Some(version));
        }
        assert_eq!(found(&[("renpy/vc_version.py", "vc_version = 606")]), None);
    }

    #[test]
    fn the_engine_in_the_game_wins_over_the_script_version() {
        for (engine, version) in [
            ("branch = 'fix'\nversion = '8.3.4.24120703'\n", "8.3.4.24120703"),
            // Ren'Py 7.5 to 7.8.
            ("official = True\nversion = u'7.8.3.24111502'\n", "7.8.3.24111502"),
        ] {
            let files = [("renpy/vc_version.py", engine), ("game/script_version.txt", "(7, 3, 5)")];
            assert_eq!(found(&files).as_deref(), Some(version));
        }
    }

    #[test]
    fn a_script_version_is_only_ever_a_few_numbers() {
        for text in [
            "", "()", "(7,)", "7, 3, 5", "(7, 3, 5", "7.3.5", "(7, , 5)", "(7, -3, 5)", "(+7, 3, 5)", "(7, 3, 5, 1, 2)",
            "(7, 3, 0x5)", "(7, 3, 99999)", "(7, 3, 99999999999999999999)", "(7, 3, 5) + (1,)", "((7, 3), 5)",
            "(7, 3, ٥)", "('7', '3')", "(7, 3, __import__('os').getpid())", "(7, 3, 5)\n(8, 0, 1)",
        ] {
            assert_eq!(found(&[("game/script_version.txt", text)]), None, "{text}");
        }
        assert_eq!(found(&[("game/script_version.txt", " (7, 3)\r\n")]).as_deref(), Some("7.3"));
        // Too long to be one, even if the numbers come first.
        let long = format!("(7, 3, 5){}", " ".repeat(10_000));
        assert_eq!(found(&[("game/script_version.txt", &long)]), None);
        let long = format!("version = '8.3.4'\n{}", "#".repeat(1_000_000));
        assert_eq!(found(&[("renpy/vc_version.py", &long)]), None);
    }

    #[test]
    #[cfg(unix)]
    fn a_version_is_not_read_through_a_link_out_of_the_title() {
        use std::os::unix::fs::symlink;
        let outside = title(&[("script_version.txt", "(7, 3, 5)")]);
        let linked_file = title(&[]);
        symlink(outside.path().join("script_version.txt"), linked_file.path().join("game/script_version.txt")).unwrap();
        assert_eq!(discover_sdk_version(linked_file.path()), None);
        let linked_folder = tempfile::tempdir().unwrap();
        symlink(outside.path(), linked_folder.path().join("game")).unwrap();
        assert_eq!(discover_sdk_version(linked_folder.path()), None);
    }

    #[test]
    fn a_mac_app_keeps_its_script_version_inside() {
        let inside = "Contents/Resources/autorun/game/script_version.txt";
        let app = title(&[(&format!("Title.app/{inside}"), "(7, 4, 2)")]);
        assert_eq!(discover_sdk_version(&app.path().join("Title.app")).as_deref(), Some("7.4.2"));
    }
}
