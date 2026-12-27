//! What is really enforced for a title on this system, in the reader's words.
//!
//! Every sentence here is a claim. Change one only together with the rules it describes and the
//! test in `tests/containment.rs` that shows it, and keep `docs/THREAT_MODEL.md` in step.

use std::path::Path;

use serde::Serialize;

use crate::db::Game;
use crate::{cores, launch_plan};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// A harmful game has no known way out. The details say what is left open by choice or by the system.
    Contained,
    /// Enforced, with a gap a harmful game could use to get out.
    Partial,
    /// The reader turned the sandbox off.
    Off,
    /// The sandbox is on and can't work here, so the title won't open.
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Protection {
    pub level: Level,
    pub summary: String,
    pub details: Vec<Detail>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Detail {
    pub topic: &'static str,
    pub enforced: bool,
    pub text: String,
}

/// Facts about this computer that change what the sandbox can promise.
#[derive(Debug, Clone, Copy)]
pub(crate) struct System {
    os: &'static str,
    display: Display,
}

/// Which other programs' windows a game can watch and type into. X11 has no walls between them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Display {
    Separate,
    /// Wayland, with X11 shared for the games that need it.
    #[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
    X11Programs,
    #[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
    Everything,
}

impl System {
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))]
    fn here(network: bool) -> Self {
        #[cfg(target_os = "linux")]
        let display = super::linux::display(network);
        #[cfg(not(target_os = "linux"))]
        let display = Display::Separate;
        Self { os: std::env::consts::OS, display }
    }
}

/// What opening `game` now would mean. `library` is where the reader keeps titles.
pub fn protection(game: &Game, app_data: &Path, library: Option<&Path>) -> Protection {
    let folder = crate::game_files::title_folder(Path::new(&game.path));
    let blocked = if !game.sandboxed {
        None
    } else if launch_plan::needs_wine(game, app_data) {
        Some(launch_plan::why_not_wine(game, app_data, library))
    } else {
        super::check_folder(&folder, app_data, library).and_then(|()| super::check_system(&folder)).err()
    };
    let core = cores::get_by_str(&game.engine);
    let writes = if crate::private_copy::is_needed(game, &folder, app_data) {
        Writes::Copy
    } else if core.writable_dirs(&folder).contains(&folder) {
        Writes::Folder
    } else {
        Writes::Saves
    };
    describe(System::here(!game.block_network), game.sandboxed, !game.block_network, writes, blocked)
}

/// What a contained title may change besides its sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Writes {
    Saves,
    Folder,
    Copy,
}

fn describe(system: System, sandboxed: bool, network: bool, writes: Writes, blocked: Option<String>) -> Protection {
    if let Some(why) = blocked {
        return Protection { level: Level::Blocked, summary: why, details: Vec::new() };
    }
    if !sandboxed {
        return Protection {
            level: Level::Off,
            summary: "The sandbox is off. This game can do anything you can: read, change and delete your files, and use the internet. Turn the sandbox on unless you trust where the game came from.".into(),
            details: Vec::new(),
        };
    }
    let detail = |topic, enforced, text: &str| Detail { topic, enforced, text: text.into() };
    let mut details = vec![
        detail("Files", true, match writes {
            Writes::Folder => "It can change its own folder and its sandbox folder, and nothing else.",
            Writes::Saves => "It can save to its sandbox and save folders, and nothing else. Its own files are read-only.",
            Writes::Copy => "It can change its private copy and its sandbox folder, and nothing else. It can’t reach the installed game. Before every launch, VNCove makes the copy’s scripts and programs the same as the installed ones again.",
        }),
        detail("Personal data", true, "It can’t read your documents, saved passwords, other games or VNCove’s library."),
    ];
    details.push(match (network, system.os) {
        (false, "macos") => detail("Network", true, "Blocked. The game opens no connections of its own, but it can still have your browser open a web page; see “Other programs”."),
        (false, _) => detail("Network", true, "Blocked."),
        (true, "linux") => detail("Network", false, "Allowed, including other devices on your network and programs on this computer."),
        (true, "macos") => detail("Network", false, "Allowed over IPv4, including other devices on your network. Programs on this computer and IPv6 stay blocked."),
        (true, _) => detail("Network", false, "Internet allowed. Other devices on your network and programs on this computer stay blocked."),
    });
    let mut level = Level::Contained;
    let mut summary = "The sandbox is on. It limits what this game can reach, but no sandbox stops everything, so still be careful with games from people you don’t know.";
    details.push(match system.os {
        "macos" => {
            level = Level::Partial;
            summary = "The sandbox is on, with a gap. A game can ask macOS to open a web page or another installed app outside the sandbox, so it could send information out even with the network off. Only play games you trust.";
            detail("Other programs", false, "It can ask macOS to open a web page or another installed app, which then runs outside the sandbox. A web page opens in your normal browser, so it could send information out even when the network is off. The game can’t use the camera or microphone.")
        }
        "linux" if system.display == Display::Separate => detail("Other programs", true, "It can’t control other programs or record the microphone."),
        "linux" if system.display == Display::X11Programs => {
            level = Level::Partial;
            summary = "The sandbox is on, with a gap. Many games need X11, so VNCove shares it with them, and programs that use X11 can watch and type into each other’s windows. A harmful game could use that against your other X11 programs. Those that use Wayland are out of its reach.";
            detail("Other programs", false, "It can see and control the windows of programs that use X11.")
        }
        "linux" => {
            level = Level::Partial;
            summary = "The sandbox is on, with a gap. This desktop uses X11, where any program can watch and type into other windows. A harmful game could use that to get out. Log in to a Wayland session to close the gap.";
            detail("Other programs", false, "It can see and control other windows, because this desktop uses X11.")
        }
        _ => detail("Other programs", true, "It can’t control other programs."),
    });
    details.push(match system.os {
        "macos" => detail("Clipboard", true, "Blocked."),
        _ => detail("Clipboard", false, "Not blocked. It may read or change what you copy, so don’t copy a password while it runs, and check what you paste."),
    });
    Protection { level, summary: summary.into(), details }
}

#[cfg(test)]
mod tests {
    use super::{Display::*, *};

    fn on(os: &'static str, display: Display, network: bool) -> Protection {
        describe(System { os, display }, true, network, Writes::Saves, None)
    }

    fn network(protection: &Protection) -> &Detail {
        protection.details.iter().find(|d| d.topic == "Network").unwrap()
    }

    #[test]
    fn x11_is_never_called_contained() {
        for display in [Everything, X11Programs] {
            let protection = on("linux", display, false);
            assert_eq!(protection.level, Level::Partial);
            let windows = protection.details.iter().find(|d| d.topic == "Other programs").unwrap();
            assert!(!windows.enforced && windows.text.contains("X11"), "{display:?}");
        }
        // On Wayland there is no other session to log in to.
        assert!(!on("linux", X11Programs, false).summary.contains("Log in"));
        assert_eq!(on("linux", Separate, false).level, Level::Contained);
    }

    #[test]
    fn network_says_what_each_system_really_leaves_open() {
        assert!(network(&on("macos", Separate, false)).enforced);
        assert!(!network(&on("macos", Separate, true)).enforced);
        assert!(network(&on("linux", Separate, true)).text.contains("programs on this computer"));
        assert!(network(&on("windows", Separate, true)).text.contains("stay blocked"));
    }

    /// macOS can't refuse the one thing a game needs to open a window without also refusing the
    /// service macOS uses to open a web page or another app, so the title page says so and does not
    /// call the sandbox complete.
    #[test]
    fn macos_tells_about_the_open_other_programs_gap() {
        let p = on("macos", Separate, false);
        assert_eq!(p.level, Level::Partial);
        assert!(p.summary.contains("web page or another installed app"));
        let other = p.details.iter().find(|d| d.topic == "Other programs").unwrap();
        assert!(!other.enforced, "the gap is not a guarantee");
        assert!(other.text.contains("open a web page or another installed app"));
        // No claim that it is blocked, and no camera or microphone, which a test does prove.
        assert!(!other.text.contains("can’t open"));
        assert!(other.text.contains("camera or microphone"));
        // Network off still names the browser route out.
        assert!(network(&p).text.contains("browser"));
    }

    /// Only macOS keeps it from a game. On Windows a game can read and change it, and nothing on
    /// Linux stops that.
    #[test]
    fn only_macos_claims_to_block_the_clipboard() {
        let named = |os| {
            let details = on(os, Separate, false).details;
            let mut named = details.into_iter().filter(|d| d.text.contains("clipboard") || d.topic == "Clipboard");
            let only = named.next().map(|d| {
                assert!(d.enforced || d.text.contains("read or change"), "{os}: {}", d.text);
                d.enforced
            });
            assert!(named.next().is_none(), "{os} says it twice");
            only
        };
        assert_eq!([named("macos"), named("windows"), named("linux")], [Some(true), Some(false), Some(false)]);
    }

    #[test]
    fn a_title_that_cannot_be_contained_claims_nothing() {
        let blocked = describe(System { os: "macos", display: Separate }, true, false, Writes::Saves, Some("why".into()));
        assert_eq!((blocked.level, blocked.summary.as_str()), (Level::Blocked, "why"));
        assert!(blocked.details.is_empty());
        let off = describe(System { os: "macos", display: Separate }, false, false, Writes::Saves, None);
        assert_eq!(off.level, Level::Off);
        assert!(off.details.is_empty());
    }

    /// The title page says the same as a launch: get an SDK, or first a folder of its own.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_windows_game_that_needs_an_sdk_says_so_on_its_page() {
        use std::fs;
        let temp = tempfile::tempdir().unwrap();
        let (ad, path) = (temp.path().join("data"), temp.path().join("Title"));
        fs::create_dir_all(path.join("game")).unwrap();
        fs::create_dir_all(path.join("Library")).unwrap();
        for (file, text) in [("Title.exe", "x"), ("game/script.rpyc", "x"), ("game/script_version.txt", "(7, 3, 5)")] {
            fs::write(path.join(file), text).unwrap();
        }
        let game: Game = serde_json::from_value(serde_json::json!({
            "id": "g", "title": "Title", "path": path, "engine": "renpy", "sandboxed": true,
            "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
        }))
        .unwrap();
        let shown = |library: &Path| {
            let protection = protection(&game, &ad, Some(library));
            assert_eq!(protection.level, Level::Blocked);
            protection.summary
        };
        assert!(shown(&temp.path().join("Library")).contains("download an SDK for Ren’Py 7"));
        // This folder also holds the reader's library.
        let why = shown(&path.join("Library"));
        assert!(why.contains("Move the game into a folder of its own"), "{why}");
    }

    #[test]
    fn nothing_is_called_safe() {
        for os in ["macos", "linux", "windows"] {
            for (display, network) in [(Separate, true), (Separate, false), (X11Programs, false), (Everything, false)] {
                let text = serde_json::to_string(&on(os, display, network)).unwrap().to_lowercase();
                for word in ["safe", "secure", "guarantee", "verified", "protected"] {
                    assert!(!text.contains(word), "{os}: {word}");
                }
            }
        }
    }
}
