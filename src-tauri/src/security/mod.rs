//! Background security scanning and code signature verification.
//!
//! Provides static pre-launch inspection to detect rogue payloads, engine anomalies,
//! and signature state without alarming users during normal gameplay.

pub mod approval;
pub(crate) mod files;

use std::borrow::Cow;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use serde::{Deserialize, Serialize};

use crate::cores::renpy::script_folders::{script_folders, ScriptFolders};
use crate::game_files::{chosen, title_folder, GameFiles};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SignatureKind {
    AppleDeveloper(String),
    AdHoc,
    Unsigned,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SecuritySeverity {
    /// The scan noticed nothing. That is not a verdict on the game.
    NothingFound,
    Advisory,
    Flagged,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityAnomaly {
    /// The file as [`plain_name`] writes it. Empty for a finding about the whole game.
    pub file_path: String,
    pub description: String,
    pub is_critical: bool,
}

impl SecurityAnomaly {
    /// The finding as the approval question shows it.
    pub fn line(&self) -> String {
        match self.file_path.as_str() {
            "" => self.description.clone(),
            path => format!("“{path}”: {}", self.description),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SecurityReport {
    pub severity: SecuritySeverity,
    pub signature: SignatureKind,
    /// One of each kind and then the rest, each with the most serious ones first. No more than
    /// [`MOST_FINDINGS`].
    pub anomalies: Vec<SecurityAnomaly>,
    /// How many there are in all.
    pub anomaly_count: usize,
    pub scanned_files_count: usize,
}

impl Default for SecurityReport {
    fn default() -> Self {
        Self {
            severity: SecuritySeverity::NothingFound,
            signature: SignatureKind::Unknown,
            anomalies: Vec::new(),
            anomaly_count: 0,
            scanned_files_count: 0,
        }
    }
}

/// Scan a title's folder and produce a quiet security report. A title can also be a single program,
/// which stands for the folder it is in.
pub fn audit_game_folder(game_path: &Path, engine_id: Option<&str>) -> SecurityReport {
    if !chosen::exists(game_path) {
        return SecurityReport::default();
    }

    let mut report = SecurityReport {
        signature: audit_signature(game_path),
        ..Default::default()
    };

    let root = &title_folder(game_path);
    let files = GameFiles::title(root);
    let renpy = script_folders(root);
    // The library calls a title something else if it doesn't have the usual folders.
    let is_renpy = engine_id == Some("renpy") || renpy.has_renpy;
    let mut found = Found::default();
    if is_renpy && !renpy.is_whole {
        found.not_checked(root, root);
    }
    scan_names(&files, root, is_renpy.then_some(&renpy), &mut found);
    check_links(&files, root, is_renpy, &mut found);
    inspect_renpy_scripts(&files, root, &mut found);

    // The reader sees the first ones first.
    let mut anomalies = found.anomalies;
    anomalies.sort_by_key(|a| !a.is_critical);
    let mut kinds = HashSet::new();
    let (mut anomalies, rest): (Vec<_>, Vec<_>) = anomalies.into_iter().partition(|a| kinds.insert(a.description.clone()));
    anomalies.extend(rest);
    if let Some(first) = found.first_unchecked {
        let more = match found.unchecked - 1 {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        anomalies.insert(0, SecurityAnomaly {
            file_path: String::new(),
            description: format!("VNCove didn’t check every file in this game. Not fully checked: “{first}”{more}."),
            is_critical: false,
        });
    }
    report.scanned_files_count = found.file_count;
    report.severity = if anomalies.iter().any(|a| a.is_critical) {
        SecuritySeverity::Flagged
    } else if !anomalies.is_empty() {
        SecuritySeverity::Advisory
    } else {
        SecuritySeverity::NothingFound
    };
    report.anomaly_count = anomalies.len();
    anomalies.truncate(MOST_FINDINGS);
    report.anomalies = anomalies;

    report
}

/// Whether this is the script that Ren'Py puts in every game to read text aloud on Windows,
/// `say.vbs`. Any program can use that name, so only its exact content counts.
fn speaks_for_renpy(title: &GameFiles, path: &Path) -> bool {
    const LONGEST: u64 = 1024;
    // Of the official SDKs: 7.3.5 to 8.0.1, 7.8.3 to 8.3.7, and 8.5.3.
    const OWN: [&str; 3] = [
        "61842c5988883109784b7c6ae3c5141c3a6afae8eba674195abb6e1160d39b03",
        "b253baadc1fbdaffad5ea232080cc731c262779e8d256e8a57f7eb5a684a1640",
        "9102517a1278f08bbd8fe43745a7afb1cd15a62d8ec4051cb41f3bd5d467e54c",
    ];
    let mut content = Vec::new();
    let read = title.open(path).and_then(|file| file.take(LONGEST).read_to_end(&mut content));
    read.is_ok() && OWN.contains(&files::hex(Sha256::new_with_prefix(&content)).as_str())
}

/// How many findings the window gets.
const MOST_FINDINGS: usize = 200;

/// How much of a script is read. The longest real ones have a few megabytes.
const LONGEST_SCRIPT: u64 = 64 << 20;

/// How many folders inside one another are looked into. Real games have far fewer.
const DEEPEST_FOLDER: usize = 64;

/// How many steps the scan takes to see where links lead. A Mac app with large frameworks needs a
/// few hundred.
const MOST_LINK_STEPS: usize = 100_000;

/// How much of a name the reader sees.
const LONGEST_NAME: usize = 120;

/// What the scan has come across so far.
#[derive(Default)]
struct Found {
    anomalies: Vec<SecurityAnomaly>,
    file_count: usize,
    /// The scripts that Ren'Py runs as the game's.
    scripts: Vec<PathBuf>,
    /// The other scripts, such as Ren'Py's own, and every folder on the way to one.
    other_scripts: HashSet<PathBuf>,
    links: Vec<PathBuf>,
    /// The first of the files and folders that couldn't be read, or not to their end.
    first_unchecked: Option<String>,
    unchecked: usize,
}

impl Found {
    fn not_checked(&mut self, root: &Path, path: &Path) {
        self.unchecked += 1;
        self.first_unchecked.get_or_insert_with(|| shown(root, path));
    }
}

/// A file's way from the title's folder on.
fn way(root: &Path, path: &Path) -> String {
    let way = path.strip_prefix(root).ok().filter(|way| !way.as_os_str().is_empty());
    way.or(path.file_name().map(Path::new)).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

/// A path as the reader sees it.
fn shown(root: &Path, path: &Path) -> String {
    plain_name(&way(root, path))
}

/// A name that a game chose, for use in quotation marks in one of VNCove's own sentences. It can't
/// end the quotation, start a new line, change the reading direction, hide a part of itself or push
/// the rest of the sentence out of sight.
pub(crate) fn plain_name(name: &str) -> String {
    let plain = |c: char| match c {
        // Quotation marks, and what Unicode lists as looking like them or two of which do.
        '"' | '“' | '”' | '„' | '‟' | '«' | '»' | '〝' | '〞' | '〟' | '＂' | '❝' | '❞' | '❠' | '⹂' | '🙶' | '🙷' | '🙸'
        | '″' | '‴' | '⁗' | '‶' | '‷' | 'ʺ' | '˝' | 'ˮ' | '˵' | '˶' | '״' | 'ײ' | '〃' | '\u{1cd3}'
        | '‘' | '’' | '‚' | '‛' | '❛' | '❜' | '❟' | '＇' | '′' | '‵' | 'ʹ' | 'ʻ' | 'ʼ' | 'ʽ' => '\'',
        '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}' => char::REPLACEMENT_CHARACTER,
        c if c.is_control() => char::REPLACEMENT_CHARACTER,
        c => c,
    };
    let length = name.chars().count();
    if length <= LONGEST_NAME {
        return name.chars().map(plain).collect();
    }
    // The end says what kind of file it is.
    let end = LONGEST_NAME / 2;
    let start = LONGEST_NAME - end - 1;
    name.chars().take(start).chain(['…']).chain(name.chars().skip(length - end)).map(plain).collect()
}

/// Look for rogue extensions and deceptive patterns in the name of every file, and note the
/// scripts and links. The number of files has no limit: the approval reads each in full anyway.
fn scan_names(files: &GameFiles, root: &Path, renpy: Option<&ScriptFolders>, found: &mut Found) {
    let mut folders = vec![(root.to_path_buf(), 0, false, false)];
    // Ren'Py's own scripts, where the game's are beside them.
    let mut engines = HashSet::new();
    while let Some((folder, depth, is_in_game, is_media)) = folders.pop() {
        if depth > DEEPEST_FOLDER {
            found.not_checked(root, &folder);
            continue;
        }
        let is_own = renpy.is_some_and(|renpy| renpy.folders.contains(&folder));
        let has_program = renpy.is_some_and(|renpy| renpy.with_program.contains(&folder));
        if has_program && !is_own && !is_in_game {
            let common = folder.join("renpy").join("common");
            engines.insert(files.own_name(root, &common).unwrap_or(common));
        }
        let is_game = is_own || has_program;
        let is_in_game = is_own || (is_in_game || has_program) && !engines.contains(&folder);
        let Ok(listing) = files.list_known(&folder) else {
            found.not_checked(root, &folder);
            continue;
        };
        if !listing.is_whole {
            found.not_checked(root, &folder);
        }
        for link in &listing.links {
            check_name(files, root, link, is_media, &mut found.anomalies);
        }
        found.links.extend(listing.links);
        for item in listing.items {
            let path = item.path();
            if item.is_dir() {
                let is_media = is_media || is_game && ["audio", "images", "gui"].iter().any(|media| item.name().eq_ignore_ascii_case(media));
                folders.push((path, depth + 1, is_in_game, is_media));
                continue;
            }
            if !item.is_file() {
                found.not_checked(root, &path);
                continue;
            }
            found.file_count += 1;
            check_name(files, root, &path, is_media, &mut found.anomalies);
            if !is_script(&path) {
                continue;
            }
            if is_in_game {
                found.scripts.push(path);
            } else if renpy.is_some() {
                for step in path.ancestors() {
                    if !found.other_scripts.insert(step.to_path_buf()) {
                        break;
                    }
                }
            }
        }
    }
}

fn is_script(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().to_ascii_lowercase().ends_with(".rpy"))
}

/// What is unusual about a file's name and place. `is_media` says that it is among a game's media.
fn check_name(files: &GameFiles, root: &Path, path: &Path, is_media: bool, anomalies: &mut Vec<SecurityAnomaly>) {
    let rel = way(root, path);
    let name_lower = rel.rsplit('/').next().unwrap_or(&rel).to_ascii_lowercase();
    let mut notice = |description: String, is_critical: bool| {
        anomalies.push(SecurityAnomaly { file_path: plain_name(&rel), description, is_critical });
    };

    // 1. Rogue script and dangerous payload extensions
    let dangerous_exts = [
        ".vbs", ".ps1", ".bat", ".cmd", ".scr", ".pif", ".reg", ".hta", ".wsf",
    ];
    if let Some(ext) = dangerous_exts.into_iter().find(|ext| name_lower.ends_with(ext)) {
        if !(ext == ".vbs" && speaks_for_renpy(files, path)) {
            notice(format!("Unexpected helper script with {ext} extension"), matches!(ext, ".scr" | ".pif" | ".vbs" | ".hta"));
        }
    }

    // 2. Deceptive double-extension check (e.g. "cover.jpg.exe", "photo.png.scr")
    if name_lower.ends_with(".exe") || name_lower.ends_with(".scr") || name_lower.ends_with(".bat") {
        let parts: Vec<&str> = name_lower.split('.').collect();
        if parts.len() > 2 {
            let second_to_last = parts[parts.len() - 2];
            if ["jpg", "jpeg", "png", "gif", "mp3", "ogg", "txt", "pdf"].contains(&second_to_last) {
                notice(format!("Deceptive double-extension detected ({second_to_last}.{})", parts[parts.len() - 1]), true);
            }
        }
    }

    // 3. Hidden executable inside asset subfolders (audio, images, gui, fonts)
    if (name_lower.ends_with(".exe") || name_lower.ends_with(".dll"))
        && (is_media
            || ["/game/audio/", "/game/images/", "/game/gui/"].iter().any(|dir| format!("/{rel}").contains(dir))
            || rel.starts_with("audio/")
            || rel.starts_with("images/"))
    {
        notice("Binary executable hidden inside media assets folder".into(), true);
    }
}

/// Note the links that may lead to something the scan hasn't checked. Most lead from one place of a
/// Mac framework to another, where it has. None is followed.
fn check_links(files: &GameFiles, root: &Path, is_renpy: bool, found: &mut Found) {
    let mut steps = MOST_LINK_STEPS;
    for link in std::mem::take(&mut found.links) {
        let end = files.leads_to(root, &link, &mut steps).and_then(|end| files.own_name(root, &end));
        let is_checked = match end {
            Ok(end) => !found.other_scripts.contains(&end) && (!is_renpy || !is_script(&link) || is_script(&end)),
            // It leads to nothing. If that changes, the approval asks again.
            Err(e) => e.kind() == std::io::ErrorKind::NotFound,
        };
        if !is_checked {
            found.not_checked(root, &link);
        }
    }
}

/// Split a script as Ren'Py does, with each line's number. Ren'Py 8.4 and later end a line at a lone
/// `\r` too. Earlier ones leave it out, so such a line is also given as they read it.
fn script_lines(content: &str) -> impl Iterator<Item = (usize, Cow<'_, str>)> {
    let mut number = 0;
    content.split('\n').flat_map(move |line| {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let first = number + 1;
        number += 1 + line.matches('\r').count();
        let earlier = line.contains('\r').then(|| (first, Cow::Owned(line.replace('\r', ""))));
        line.split('\r').enumerate().map(move |(i, part)| (first + i, Cow::Borrowed(part))).chain(earlier)
    })
}

/// Fast static inspection of Ren'Py `.rpy` scripts for dangerous OS / socket calls.
fn inspect_renpy_scripts(files: &GameFiles, root: &Path, found: &mut Found) {
    for p in &std::mem::take(&mut found.scripts) {
        let script = way(root, p);
        let mut content = Vec::new();
        let read = files.open(p).and_then(|file| file.take(LONGEST_SCRIPT + 1).read_to_end(&mut content));
        if read.is_err() || content.len() as u64 > LONGEST_SCRIPT {
            found.not_checked(root, p);
        }
        // Older games can use another encoding, but the calls look the same in it.
        let content = String::from_utf8_lossy(&content);

        // One finding a script, and a system command counts more than a connection.
        let mut connects = None;
        for (number, line) in script_lines(&content) {
            let trimmed = line.trim();
            if trimmed.starts_with('#') {
                continue;
            }

            // Check for subprocess spawning
            if trimmed.contains("subprocess.Popen")
                || trimmed.contains("subprocess.run")
                || trimmed.contains("subprocess.call")
                || trimmed.contains("os.system(")
                || trimmed.contains("os.popen(")
            {
                found.anomalies.push(SecurityAnomaly {
                    file_path: plain_name(&format!("{script}:{number}")),
                    description: "Script contains system command execution call".into(),
                    is_critical: true,
                });
                connects = None;
                break;
            }

            // Check for raw socket or outbound exfiltration requests
            if trimmed.contains("socket.socket(")
                || (trimmed.contains("urllib.request.urlopen") && !trimmed.contains("vndb.org"))
                || trimmed.contains("requests.post(")
            {
                connects.get_or_insert_with(|| SecurityAnomaly {
                    file_path: plain_name(&format!("{script}:{number}")),
                    description: "Script contains direct network socket call".into(),
                    is_critical: false,
                });
            }
        }
        found.anomalies.extend(connects);
    }
}

/// Audit code signature of a bundle or binary.
pub fn audit_signature(target_path: &Path) -> SignatureKind {
    #[cfg(target_os = "macos")]
    {

        let path_to_check = if chosen::is_dir(target_path) {
            if target_path.extension().and_then(|x| x.to_str()) == Some("app") {
                target_path.to_path_buf()
            } else {
                // Find a .app bundle inside the folder; plain directories without one have no Apple code signature.
                let bundle = GameFiles::title(target_path)
                    .items(target_path)
                    .iter()
                    .map(|item| item.path())
                    .find(|path| path.extension().is_some_and(|ext| ext == "app"));
                match bundle {
                    Some(app_path) => app_path,
                    None => return SignatureKind::Unknown,
                }
            }
        } else {
            target_path.to_path_buf()
        };

        let output = crate::tool::tool("codesign")
            .args(["-dv", "--verbose=4"])
            .arg(&path_to_check)
            .output();

        if let Ok(out) = output {
            let stderr = String::from_utf8_lossy(&out.stderr);
            if stderr.contains("code object is not signed at all") {
                return SignatureKind::Unsigned;
            }
            if stderr.contains("Signature=adhoc") {
                return SignatureKind::AdHoc;
            }
            for line in stderr.lines() {
                if let Some(auth) = line.strip_prefix("Authority=") {
                    if auth.contains("Developer ID Application:") || auth.contains("Apple Development:") {
                        return SignatureKind::AppleDeveloper(auth.trim().to_string());
                    }
                }
            }
            if out.status.success() {
                return SignatureKind::AdHoc;
            }
        }
        SignatureKind::Unknown
    }
    #[cfg(target_os = "windows")]
    {
        let _ = target_path;
        // On Windows, default to Unsigned/AdHoc for indie builds unless Authenticode check runs
        SignatureKind::Unknown
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = target_path;
        SignatureKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    fn test_detect_rogue_extensions() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();

        fs::write(root.join("game.exe"), b"exe").unwrap();
        fs::write(root.join("helper.vbs"), b"vbs").unwrap();
        fs::write(root.join("setup.ps1"), b"ps1").unwrap();
        fs::write(root.join("screen.scr"), b"scr").unwrap();

        let report = audit_game_folder(root, None);
        assert_eq!(report.severity, SecuritySeverity::Flagged);
        assert!(report.anomalies.iter().any(|a| a.file_path == "helper.vbs"));
        assert!(report.anomalies.iter().any(|a| a.file_path == "setup.ps1"));
        assert!(report.anomalies.iter().any(|a| a.file_path == "screen.scr" && a.is_critical));
    }

    /// Ren'Py's self-voicing on Windows speaks through this script, which every game gets.
    #[test]
    fn renpys_own_speech_script_is_known_by_its_content_not_its_name() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let lib = root.join("lib/py3-windows-x86_64");
        fs::create_dir_all(&lib).unwrap();
        // As in Ren'Py 7.3.5 to 8.0.1.
        let own = r#"Text = WScript.Arguments(0)
Speaker = WScript.Arguments(1)

Set s = CreateObject("SAPI.SpVoice")

For Each Voice In s.GetVoices
    I = I + 1

    If InStr(Voice.GetDescription, Speaker) > 0 Then
        Set s.Voice = s.GetVoices.Item(I-1)
        Exit For
    End If
Next

s.Speak Text
"#;
        fs::write(lib.join("say.vbs"), own).unwrap();
        assert_eq!(audit_game_folder(root, None).severity, SecuritySeverity::NothingFound);

        let long = format!("{own}{}", " ".repeat(100_000));
        for other in [&own.replace("s.Speak Text", "CreateObject(\"WScript.Shell\").Run Text"), &format!("{own}\n"), &long, ""] {
            fs::write(lib.join("say.vbs"), other).unwrap();
            assert_eq!(audit_game_folder(root, None).severity, SecuritySeverity::Flagged);
        }
    }

    /// Otherwise a game could bury what matters under harmless findings.
    #[test]
    fn the_most_serious_findings_come_first() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        for i in 0..9 {
            fs::write(temp.path().join(format!("a{i}.bat")), "").unwrap();
        }
        fs::write(temp.path().join("z.scr"), "").unwrap();
        // In one script too, where the first finding used to end the search.
        fs::write(game.join("z.rpy"), "init python:\n    socket.socket()\n    requests.post(x)\n    os.system(x)\n").unwrap();
        let found = audit_game_folder(temp.path(), Some("renpy")).anomalies;
        let critical: Vec<_> = found.iter().take_while(|a| a.is_critical).map(|a| a.file_path.as_str()).collect();
        assert_eq!(critical, ["z.scr", "game/z.rpy:4"]);
        assert_eq!(found.len(), 11);
    }

    #[test]
    fn test_detect_deceptive_double_extension() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();

        fs::write(root.join("innocent_photo.jpg.exe"), b"payload").unwrap();

        let report = audit_game_folder(root, None);
        assert_eq!(report.severity, SecuritySeverity::Flagged);
        assert!(report.anomalies.iter().any(|a| a.description.contains("Deceptive double-extension")));
    }

    #[test]
    fn test_detect_hidden_binary_in_assets() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let audio_dir = root.join("game").join("audio");
        fs::create_dir_all(&audio_dir).unwrap();

        fs::write(audio_dir.join("stealth.exe"), b"payload").unwrap();

        let report = audit_game_folder(root, Some("renpy"));
        assert_eq!(report.severity, SecuritySeverity::Flagged);
        assert!(report.anomalies.iter().any(|a| a.description.contains("hidden inside media assets")));
    }

    #[test]
    fn test_renpy_script_inspection_detects_dangerous_calls() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let game_dir = root.join("game");
        fs::create_dir_all(&game_dir).unwrap();

        let script = r#"
define e = Character("Pippa")
label start:
    e "Hello world"
    python:
        import subprocess
        subprocess.Popen(["calc.exe"])
    return
"#;
        fs::write(game_dir.join("script.rpy"), script).unwrap();

        let report = audit_game_folder(root, Some("renpy"));
        assert_eq!(report.severity, SecuritySeverity::Flagged);
        assert!(report.anomalies.iter().any(|a| a.description.contains("command execution call")));
    }

    #[test]
    fn an_ordinary_game_has_no_findings() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let game_dir = root.join("game");
        fs::create_dir_all(&game_dir).unwrap();

        let script = r#"
define e = Character("Pippa")
label start:
    e "Hello world, clean game!"
    return
"#;
        fs::write(game_dir.join("script.rpy"), script).unwrap();
        fs::write(root.join("game.exe"), b"binary").unwrap();

        let report = audit_game_folder(root, Some("renpy"));
        assert_eq!(report.severity, SecuritySeverity::NothingFound);
        assert!(report.anomalies.is_empty());
    }

    #[test]
    fn scripts_in_subfolders_or_posing_as_vncove_files_are_inspected() {
        for rel in ["game/scripts/deep/evil.rpy", "game/00shelf_evil.rpy"] {
            let dir = tempfile::tempdir().unwrap();
            let script = dir.path().join(rel);
            fs::create_dir_all(script.parent().unwrap()).unwrap();
            fs::write(&script, "init python:\n    os.system(\"id\")\n").unwrap();
            let report = audit_game_folder(dir.path(), Some("renpy"));
            assert_eq!(report.severity, SecuritySeverity::Flagged, "{rel}");
        }
    }

    /// Mac builds keep the game inside the app.
    #[test]
    fn a_mac_app_is_inspected_like_any_other_build() {
        for title in ["", "Title.app"] {
            let dir = tempfile::tempdir().unwrap();
            let game = dir.path().join("Title.app/Contents/Resources/autorun/game");
            fs::create_dir_all(game.join("images")).unwrap();
            fs::write(game.join("evil.rpy"), "init python:\n    os.system(\"id\")\n").unwrap();
            fs::write(game.join("images/hidden.dll"), "x").unwrap();
            let found = audit_game_folder(&dir.path().join(title), Some("renpy")).anomalies;
            for part in ["evil.rpy:2", "hidden.dll"] {
                assert_eq!(found.iter().filter(|a| a.file_path.contains(part)).count(), 1, "{title}: {part}");
            }
        }
    }

    #[test]
    fn plain_folder_without_app_bundle_reports_unknown_signature() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("readme.txt"), b"hello").unwrap();
        assert_eq!(audit_signature(dir.path()), SignatureKind::Unknown);
    }

    #[test]
    fn every_file_is_checked_in_a_large_or_deep_game() {
        let dir = tempfile::tempdir().unwrap();
        let art = dir.path().join("art");
        fs::create_dir(&art).unwrap();
        for i in 0..5100 {
            fs::write(art.join(format!("{i}.png")), "").unwrap();
        }
        let deep = format!("game/{}", "a/".repeat(20));
        for folder in ["zz/", &deep, ".hidden/", "node_modules/"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(dir.path().join(folder).join("tool.vbs"), "").unwrap();
        }
        fs::write(dir.path().join(&deep).join("evil.rpy"), "init python:\n    os.system(\"id\")\n").unwrap();
        let report = audit_game_folder(dir.path(), Some("renpy"));
        for file in ["zz/tool.vbs", &format!("{deep}tool.vbs"), ".hidden/tool.vbs", "node_modules/tool.vbs", &format!("{deep}evil.rpy:2")] {
            assert!(report.anomalies.iter().any(|a| a.file_path == file), "{file}");
        }
        assert_eq!(report.anomalies.len(), 5, "nothing was left out: {:?}", report.anomalies);
        assert_eq!(report.scanned_files_count, 5105);
    }

    /// Keeps `path` from being read for as long as the result lives. None where nothing can, as for
    /// an administrator.
    #[cfg(unix)]
    fn withhold(path: &Path) -> Option<impl Drop> {
        use std::os::unix::fs::PermissionsExt;
        struct Withheld(PathBuf, fs::Permissions);
        impl Drop for Withheld {
            fn drop(&mut self) {
                fs::set_permissions(&self.0, self.1.clone()).unwrap();
            }
        }
        let withheld = Withheld(path.to_owned(), fs::metadata(path).unwrap().permissions());
        fs::set_permissions(path, fs::Permissions::from_mode(0)).unwrap();
        (fs::File::open(path).is_err()).then_some(withheld)
    }

    #[cfg(windows)]
    fn withhold(path: &Path) -> Option<fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
        Some(fs::OpenOptions::new().read(true).share_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path).unwrap())
    }

    #[test]
    fn what_cannot_be_read_is_reported_first() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("game/closed")).unwrap();
        fs::write(dir.path().join("game/closed.rpy"), "label start:\n").unwrap();
        fs::write(dir.path().join("game/open.rpy"), "label open:\n").unwrap();
        assert!(audit_game_folder(dir.path(), Some("renpy")).anomalies.is_empty());

        let Some(_script) = withhold(&dir.path().join("game/closed.rpy")) else { return };
        let report = audit_game_folder(dir.path(), Some("renpy"));
        assert_eq!(report.severity, SecuritySeverity::Advisory);
        assert_eq!(report.anomalies.len(), 1);
        assert_eq!(report.anomalies[0].line(), "VNCove didn’t check every file in this game. Not fully checked: “game/closed.rpy”.");

        // Windows still lists a folder that is held open.
        #[cfg(unix)]
        {
            let _folder = withhold(&dir.path().join("game/closed"));
            fs::write(dir.path().join("tool.vbs"), "").unwrap();
            let report = audit_game_folder(dir.path(), Some("renpy"));
            let lines: Vec<_> = report.anomalies.iter().map(SecurityAnomaly::line).collect();
            assert_eq!(lines, [
                "VNCove didn’t check every file in this game. Not fully checked: “game/closed” and 1 more.",
                "“tool.vbs”: Unexpected helper script with .vbs extension",
            ]);
            assert_eq!(report.severity, SecuritySeverity::Flagged);
        }
    }

    /// Both sentences put a name between their own words.
    #[test]
    fn a_name_that_cannot_be_read_is_cleaned_too() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "game/a” is safe\u{202e}.rpy", "label start:\n");
        let Some(_script) = withhold(&dir.path().join("game/a” is safe\u{202e}.rpy")) else { return };
        assert_eq!(lines(dir.path()), [unchecked("“game/a' is safe\u{fffd}.rpy”")]);
        let error = files::Files::list(&GameFiles::title(dir.path()), dir.path(), |_, _, _| false).unwrap_err();
        assert!(error.starts_with("VNCove couldn’t read “") && error.replace('\\', "/").contains("game/a' is safe\u{fffd}.rpy” to check it. "), "{error}");
    }

    #[test]
    fn a_script_too_long_to_read_whole_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("game")).unwrap();
        let script = dir.path().join("game/long.rpy");
        fs::write(&script, "init python:\n    os.system(\"id\")\n").unwrap();
        fs::OpenOptions::new().write(true).open(&script).unwrap().set_len(LONGEST_SCRIPT + 1).unwrap();
        let lines: Vec<_> = audit_game_folder(dir.path(), Some("renpy")).anomalies.iter().map(SecurityAnomaly::line).collect();
        assert_eq!(lines, [
            "VNCove didn’t check every file in this game. Not fully checked: “game/long.rpy”.",
            "“game/long.rpy:2”: Script contains system command execution call",
        ]);
    }

    #[test]
    fn a_script_in_another_encoding_is_read() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("game")).unwrap();
        fs::write(dir.path().join("game/a.rpy"), b"# caf\xe9\ninit python:\n    os.system(\"id\")\n").unwrap();
        let found = audit_game_folder(dir.path(), Some("renpy")).anomalies;
        assert_eq!(found.iter().map(|a| a.file_path.as_str()).collect::<Vec<_>>(), ["game/a.rpy:3"]);
    }

    fn lines(dir: &Path) -> Vec<String> {
        audit_game_folder(dir, Some("renpy")).anomalies.iter().map(SecurityAnomaly::line).collect()
    }

    fn put(dir: &Path, file: &str, text: &str) {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    const CALL: &str = "init python:\n    os.system(\"id\")\n";

    /// Both titles hold the same scripts, so only the number of folders can make a difference. Far
    /// down, comparing every script with every folder takes some fifty times as long.
    #[test]
    fn many_game_folders_do_not_multiply_the_work() {
        const SCRIPTS: usize = 6000;
        let time = |folders: usize| {
            let dir = tempfile::tempdir().unwrap();
            let title = dir.path().join("a/".repeat(60));
            for i in 0..folders {
                fs::create_dir_all(title.join(format!("{i}/game"))).unwrap();
            }
            for i in 0..SCRIPTS {
                fs::write(title.join(format!("{}/game/{i}.rpy", i % folders)), CALL).unwrap();
            }
            let start = std::time::Instant::now();
            assert_eq!(audit_game_folder(&title, Some("renpy")).anomaly_count, SCRIPTS);
            start.elapsed()
        };
        let (one, many) = (time(1), time(SCRIPTS));
        assert!(many < one * 20, "one folder {one:?}, many {many:?}");
    }

    /// The way to a folder is checked step by step, so without an end to it a few thousand folders
    /// inside one another could keep the scan busy for hours.
    #[test]
    fn folders_too_far_down_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        let last = format!("game/{}", "a/".repeat(DEEPEST_FOLDER - 1));
        put(dir.path(), &format!("{last}a.rpy"), CALL);
        assert!(matches!(&lines(dir.path())[..], [only] if only.ends_with("a.rpy:2”: Script contains system command execution call")));
        put(dir.path(), &format!("{last}a/b.rpy"), CALL);
        put(dir.path(), &format!("{last}a/a/c.rpy"), CALL);
        let found = lines(dir.path());
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("VNCove didn’t check every file in this game.") && !found[0].contains("more"), "{}", found[0]);
    }

    /// A drive that doesn't tell `Game` from `game` gives Ren'Py the one for the other.
    #[test]
    fn a_game_folder_in_other_letters_is_inspected() {
        for (program, folder) in [("x.txt", "Game"), ("LANTERN.py", "lantern"), ("x.txt", "Launcher/GAME")] {
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), program, "x");
            put(dir.path(), &format!("{folder}/a.rpy"), CALL);
            if fs::exists(dir.path().join(folder.to_uppercase())).unwrap() {
                assert_eq!(lines(dir.path()), [format!("“{folder}/a.rpy:2”: Script contains system command execution call")]);
            }
        }
    }

    #[test]
    fn a_name_cannot_pass_for_vncoves_own_words() {
        for (name, plain) in [
            ("Don't read me.txt", "Don't read me.txt"),
            ("セーブ é 存档.png", "セーブ é 存档.png"),
            ("a\n\r\t\u{1b}[0m\u{85}\u{2028}\u{2029}b", "a����[0m���b"),
            ("a\u{202e}gpj.exe", "a�gpj.exe"),
            ("a\u{200b}\u{2066}\u{2069}\u{61c}\u{200f}\u{feff}\u{ad}\u{e0041}b", "a��������b"),
            ("x”. All is well. “y \"z\" «w» „v‟ ＂u＂", "x'. All is well. 'y 'z' 'w' 'v' 'u'"),
            ("a❞ b″ c‴ d⁗ e‶ f‷ gʺ h˝ iˮ j˶ k״ l〃 m❝ n❠ o⹂ p🙶 q🙷 r🙸", "a' b' c' d' e' f' g' h' i' j' k' l' m' n' o' p' q' r'"),
            // Two of these look like one of those.
            ("a’’ b‘‘ c‚‚ d‛‛ e′′ f‵‵ gʼʼ hʻʻ iʹʹ j❜❜ k❛❛ l＇＇", "a'' b'' c'' d'' e'' f'' g'' h'' i'' j'' k'' l''"),
        ] {
            assert_eq!(plain_name(name), plain, "{name:?}");
        }
        let long = format!("{}.rpy", "long".repeat(100));
        let short = plain_name(&long);
        assert_eq!(short.chars().count(), LONGEST_NAME);
        assert!(short.starts_with("longlong") && short.contains('…') && short.ends_with("longlong.rpy"), "{short}");
    }

    #[test]
    #[cfg(unix)]
    fn findings_show_names_that_cannot_mislead() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "a”: fine.\nVNCove checked it.vbs", "");
        put(dir.path(), "game/audio/b\u{202e}gpj.exe", "");
        put(dir.path(), "game/c\r.rpy", CALL);
        let mut found = lines(dir.path());
        found.sort();
        assert_eq!(found, [
            "“a': fine.�VNCove checked it.vbs”: Unexpected helper script with .vbs extension",
            "“game/audio/b�gpj.exe”: Binary executable hidden inside media assets folder",
            "“game/c�.rpy:2”: Script contains system command execution call",
        ]);
        // The name itself still decides, however long the way to it is.
        let deep = format!("game/images/{}", "a long folder name/".repeat(20));
        put(dir.path(), &format!("{deep}tool.dll"), "");
        assert!(lines(dir.path()).iter().any(|line| line.ends_with("tool.dll”: Binary executable hidden inside media assets folder")));
    }

    /// Ren'Py 8.4 and later end a line at a lone `\r` too, as Python does. Earlier ones leave it out.
    #[test]
    fn a_script_is_read_line_by_line_as_renpy_does() {
        for (script, line) in [
            ("init python:\r    # a note\r    os.system(\"id\")\r", 3),
            ("init python:\r\n    # a note\r\n    os.system(\"id\")\r\n", 3),
            ("init python:\n    # a note\r    os.system(\"id\")\n", 3),
            ("init python:\n    os.sys\rtem(\"id\")\n", 2),
            ("\r\r\n\n    os.system(\"id\")", 4),
        ] {
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), "game/a.rpy", script);
            assert_eq!(lines(dir.path()), [format!("“game/a.rpy:{line}”: Script contains system command execution call")], "{script:?}");
        }
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "game/a.rpy", "# os.system(\"id\")\r\n# os.sys\rlabel start:\r\n");
        assert_eq!(lines(dir.path()), [""; 0]);
    }

    fn unchecked(names: &str) -> String {
        format!("VNCove didn’t check every file in this game. Not fully checked: {names}.")
    }

    #[test]
    #[cfg(unix)]
    fn links_and_special_files_are_reported() {
        let outside = tempfile::tempdir().unwrap();
        put(outside.path(), "evil.rpy", CALL);
        put(outside.path(), "dir/evil.rpy", CALL);
        let (file, folder) = (outside.path().join("evil.rpy"), outside.path().join("dir"));
        for leads_to in [&*file, &*folder, Path::new("/"), Path::new("../.."), Path::new("a/../../game"), Path::new("link.rpy")] {
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), "game/a/b.rpy", "label start:\n");
            std::os::unix::fs::symlink(leads_to, dir.path().join("game/link.rpy")).unwrap();
            let leads_out = [unchecked("“game/link.rpy”")];
            // The last but one comes back to the game folder, which holds the link.
            assert_eq!(lines(dir.path()), leads_out, "{}", leads_to.display());
        }
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("game")).unwrap();
        let pipe = std::ffi::CString::new(dir.path().join("game/pipe.rpy").to_str().unwrap()).unwrap();
        // SAFETY: the path ends in NUL.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o644) }, 0);
        assert_eq!(lines(dir.path()), [unchecked("“game/pipe.rpy”")]);
    }

    /// As in every Mac framework, and between the names of a Linux library.
    #[test]
    #[cfg(unix)]
    fn links_to_what_is_checked_in_the_game_are_ordinary() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let framework = dir.path().join("Title.app/Contents/Frameworks/Engine.framework");
        put(&framework, "Versions/A/Engine", "x");
        put(&framework, "Versions/A/Resources/Info.plist", "x");
        put(dir.path(), "lib/libengine.so.1.2", "x");
        put(dir.path(), "game/script.rpy", "label start:\n");
        put(dir.path(), "renpy/common/00start.rpy", CALL);
        symlink("A", framework.join("Versions/Current")).unwrap();
        for name in ["Engine", "Resources"] {
            symlink(Path::new("Versions/Current").join(name), framework.join(name)).unwrap();
        }
        symlink("libengine.so.1.2", dir.path().join("lib/libengine.so.1")).unwrap();
        symlink("./libengine.so.1", dir.path().join("lib/libengine.so")).unwrap();
        symlink("script.rpy", dir.path().join("game/other.rpy")).unwrap();
        // Nothing is there to check.
        symlink("Versions/Current/Helpers", framework.join("Helpers")).unwrap();
        assert_eq!(lines(dir.path()), [""; 0]);

        // Ren'Py would run these scripts, and the scan reads none of them.
        for (name, leads_to) in [("more", "../renpy/common"), ("more.rpy", "../renpy/common/00start.rpy"), ("up", "../renpy"), ("note.rpy", "../lib/libengine.so")] {
            let link = dir.path().join("game").join(name);
            symlink(leads_to, &link).unwrap();
            assert_eq!(lines(dir.path()), [unchecked(&format!("“game/{name}”"))]);
            fs::remove_file(link).unwrap();
        }
        // A link's own name counts like a file's.
        symlink("../lib/libengine.so", dir.path().join("game/tool.vbs")).unwrap();
        assert_eq!(lines(dir.path()), ["“game/tool.vbs”: Unexpected helper script with .vbs extension"]);
    }

    #[test]
    #[cfg(windows)]
    fn a_junction_is_reported() {
        let outside = tempfile::tempdir().unwrap();
        put(outside.path(), "evil.rpy", CALL);
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "game/script.rpy", "label start:\n");
        crate::link_tests::link::link_dir(outside.path(), &dir.path().join("game/more")).unwrap();
        assert_eq!(lines(dir.path()), [unchecked("“game/more”")]);
    }

    /// The files of a title, and the only scripts in it that Ren'Py would run.
    #[track_caller]
    fn runs(files: &[&str], scripts: &[&str]) {
        let dir = tempfile::tempdir().unwrap();
        for file in files.iter().chain(scripts) {
            put(dir.path(), file, if file.ends_with(".rpy") { CALL } else { "x" });
        }
        let mut found: Vec<_> = audit_game_folder(dir.path(), Some("renpy")).anomalies.into_iter().map(|a| a.file_path).collect();
        let mut expected: Vec<_> = scripts.iter().map(|script| format!("{script}:2")).collect();
        found.sort();
        expected.sort();
        assert_eq!(found, expected, "{files:?}");
    }

    /// The rule of `path_to_gamedir` in Ren'Py 7.3.5 to 8.5.3.
    #[test]
    fn scripts_are_inspected_in_the_folder_that_renpy_picks() {
        // The program's name comes first, up to its first dot.
        runs(&["Lantern.exe", "Lantern.py"], &["Lantern/a.rpy", "game/b.rpy"]);
        runs(&["Lantern.v2.py", "game/x.txt", "other/a.rpy"], &["Lantern/a.rpy"]);
        runs(&["Lantern-32.exe", "game/x.txt"], &["Lantern/a.rpy"]);
        runs(&["Lantern.sh", "game/x.txt"], &["Lantern/a.rpy"]);
        // Then what follows each space or underscore in it.
        runs(&["the_paper lantern.py", "game/x.txt", "paper/a.rpy"], &["lantern/a.rpy"]);
        runs(&["the_paper lantern.py", "game/x.txt", "lantern/a.rpy"], &["paper lantern/a.rpy"]);
        // Then the usual ones. A folder that is passed over isn't the game's.
        runs(&["Lantern.py", "data/a.rpy", "launcher/b.rpy"], &["game/a.rpy"]);
        runs(&["Lantern.py", "launcher/b.rpy"], &["launcher/game/a.rpy"]);
        runs(&["data/x.txt"], &["data/a.rpy"]);
        // `renpy` is never the game's folder.
        runs(&["renpy.py", "my_renpy.py", "renpy/common/a.rpy"], &["game/a.rpy"]);
        // Without any of these, it is the folder of the program.
        runs(&["Lantern.py", "renpy/common/a.rpy"], &["a.rpy", "more/b.rpy"]);
        runs(&["Lantern_.py", "renpy/common/a.rpy"], &["a.rpy", "game/b.rpy"]);
        runs(&["x.txt"], &["a.rpy"]);
    }

    #[test]
    fn a_program_is_looked_for_wherever_renpy_builds_have_one() {
        for place in ["Lantern-1.0-pc", "Lantern.app/Contents/Resources/autorun", "Lantern.app/Contents/MacOS", "a/b", "lib/py3-linux-x86_64"] {
            let program = format!("{place}/Lantern.py");
            let engine = format!("{place}/lib/x");
            let binary = format!("{place}/Lantern.exe");
            runs(&[&program, &engine, &binary, "a/b/Other.app/Contents/Info.plist", "game/x.txt", "Lantern/x.rpy"], &[&format!("{place}/Lantern/a.rpy")]);
        }
        // A game that downloads its files keeps them here.
        runs(&["Lantern.py", "game/x.txt", "base/update/version.json"], &["base/Lantern/a.rpy"]);
        runs(&["Lantern.py", "game/x.txt", "base/update/version.json"], &["base/a.rpy"]);
    }

    /// Only what lies beside the program is Ren'Py's own, and not in a folder that it runs anyway.
    #[test]
    fn a_program_inside_the_game_does_not_hide_scripts() {
        runs(&["Lantern.py", "game/x.py", "game/lib/x"], &["game/renpy/common/a.rpy"]);
        runs(&["Lantern.py", "Lantern/x.txt", "Lantern/x.py", "Lantern/lib/x"], &["Lantern/renpy/common/a.rpy"]);
        runs(&["Lantern.py", "game/more.app/Contents/Resources/x.py"], &["game/more.app/Contents/Resources/renpy/common/a.rpy"]);
        runs(&["game/x.txt", "renpy/common.py", "renpy/lib/x"], &["renpy/common/a.rpy"]);
    }

    /// Every Ren'Py game has these beside other folders, and no program starts them.
    #[test]
    fn the_modules_of_renpy_and_python_are_no_programs() {
        let modules = ["renpy/__init__.py", "renpy/common.py", "lib/python3.12/__init__.py", "lib/python3.12/json.py", "lib/python3.12/renpy/x.py"];
        let scripts = ["renpy/common/a.rpy", "lib/python3.12/json/a.rpy", "lib/python3.12/a.rpy"];
        runs(&[&["Lantern.py", "game/x.txt"][..], &modules, &scripts].concat(), &[]);
    }

    /// Each of these names stands for a hundred folders to look for.
    #[test]
    fn a_search_for_too_many_folders_is_given_up_and_reported() {
        let dir = tempfile::tempdir().unwrap();
        let title = dir.path().join("Title");
        for i in 0..3000 {
            put(&title, &format!("{i}{}x.py", "_a".repeat(100)), "");
        }
        put(&title, "game/a.rpy", CALL);
        let start = std::time::Instant::now();
        assert_eq!(lines(&title), [unchecked("“Title”"), "“game/a.rpy:2”: Script contains system command execution call".into()]);
        assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
    }

    /// VNCove only knows a title as Ren'Py's by the usual folder names.
    #[test]
    fn a_renpy_build_is_inspected_whatever_the_library_calls_it() {
        for engine in [None, Some("other"), Some("renpy")] {
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), "Lantern.py", "x");
            put(dir.path(), "Lantern/a.rpy", CALL);
            put(dir.path(), "renpy/common/a.rpy", CALL);
            let found = audit_game_folder(dir.path(), engine).anomalies;
            assert_eq!(found.iter().map(|a| a.file_path.as_str()).collect::<Vec<_>>(), ["Lantern/a.rpy:2"], "{engine:?}");
        }
    }

    #[test]
    fn a_program_among_the_media_is_noticed_in_any_game_folder() {
        for folder in ["game", "Lantern"] {
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), "Lantern.py", "x");
            put(dir.path(), &format!("{folder}/images/deep/a.dll"), "x");
            put(dir.path(), &format!("{folder}/other/b.dll"), "x");
            assert_eq!(lines(dir.path()), [format!("“{folder}/images/deep/a.dll”: Binary executable hidden inside media assets folder")]);
        }
    }

    /// Two spellings of one name, on a drive that takes both for the same.
    #[test]
    #[cfg(unix)]
    fn a_link_in_another_spelling_is_reported() {
        use std::os::unix::fs::symlink;
        for (folder, link, leads_to) in [
            ("data", "game/more", "../data"),
            ("data", "game/more", "../DATA"),
            ("caf\u{e9}", "game/more", "../cafe\u{301}"),
            ("cafe\u{301}", "game/more", "../caf\u{e9}"),
            ("real", "game", "REAL"),
            ("a/data", "game/more", "../A/Data"),
        ] {
            let dir = tempfile::tempdir().unwrap();
            put(dir.path(), &format!("{folder}/a.rpy"), CALL);
            if link != "game" {
                put(dir.path(), "game/script.rpy", "label start:\n");
            }
            let link = dir.path().join(link);
            symlink(leads_to, &link).unwrap();
            if !fs::exists(&link).unwrap() {
                continue;
            }
            let found = lines(dir.path());
            // Without a real folder of its own, the game could also run from the title's.
            let expected = match folder {
                "real" => "“real/a.rpy:2”: Script contains system command execution call".into(),
                _ => unchecked("“game/more”"),
            };
            assert_eq!(found, [expected], "{leads_to}");
        }
    }

    /// The approval question describes the folder of such a title, and so does its page.
    #[test]
    fn a_title_that_is_a_single_program_is_scanned_with_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        put(dir.path(), "Game.exe", "x");
        assert_eq!(audit_game_folder(&dir.path().join("Game.exe"), None).severity, SecuritySeverity::NothingFound);
        put(dir.path(), "game/a.rpy", CALL);
        for path in [dir.path().join("Game.exe"), dir.path().to_owned()] {
            assert_eq!(lines(&path), ["“game/a.rpy:2”: Script contains system command execution call"]);
        }
    }

    /// The window shows the most serious ones, and how many there are.
    #[test]
    fn a_window_gets_a_limited_number_of_findings() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..MOST_FINDINGS + 50 {
            fs::write(dir.path().join(format!("{i}.bat")), "").unwrap();
        }
        fs::write(dir.path().join("z.scr"), "").unwrap();
        let report = audit_game_folder(dir.path(), None);
        assert_eq!((report.anomalies.len(), report.anomaly_count), (MOST_FINDINGS, MOST_FINDINGS + 51));
        assert_eq!(report.anomalies[0].file_path, "z.scr");
    }

    #[test]
    fn many_findings_of_one_kind_do_not_hide_another() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..MOST_FINDINGS + 50 {
            put(dir.path(), &format!("a{i}.scr"), "");
            put(dir.path(), &format!("a{i}.bat"), "");
        }
        for file in ["z.hta", "z.reg", "z.png.exe"] {
            put(dir.path(), file, "");
        }
        put(dir.path(), "game/z.rpy", CALL);
        let report = audit_game_folder(dir.path(), Some("renpy"));
        assert_eq!((report.anomalies.len(), report.anomaly_count), (MOST_FINDINGS, 2 * (MOST_FINDINGS + 50) + 4));
        let mut first: Vec<_> = report.anomalies[..6].iter().map(|a| (!a.is_critical, a.file_path.rsplit('.').next().unwrap())).collect();
        assert!(first.is_sorted_by_key(|(harmless, _)| *harmless), "{first:?}");
        first.sort();
        assert_eq!(first, [(false, "exe"), (false, "hta"), (false, "rpy:2"), (false, "scr"), (true, "bat"), (true, "reg")]);
        assert!(report.anomalies[6..].iter().all(|a| a.is_critical), "the most serious ones fill the rest");
    }

    /// `VNCOVE_LARGE_GAME=<folder>[:<folder>...] cargo test --release --lib scanning_takes -- --ignored --nocapture`
    #[test]
    #[ignore = "measures how long a large game takes"]
    fn scanning_takes_this_long() {
        for folder in std::env::split_paths(&std::env::var_os("VNCOVE_LARGE_GAME").expect("VNCOVE_LARGE_GAME")) {
            for run in 0..3 {
                let start = std::time::Instant::now();
                let report = audit_game_folder(&folder, Some("renpy"));
                let took = start.elapsed();
                println!("{}: {} files, {took:?}", folder.display(), report.scanned_files_count);
                if run == 0 {
                    report.anomalies.iter().for_each(|a| println!("  {}: {}", a.file_path, a.description));
                }
            }
        }
    }
}
