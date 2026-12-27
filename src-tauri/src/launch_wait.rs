//! Waiting for a title that was just started, until its game is up or clearly isn't coming.

use std::time::{Duration, Instant};

use crate::cores::host;

/// How long nothing of a title may run before it counts as ended. Some launchers end well before
/// the game they started is there. Nothing tells those from a game that has ended, so this is also
/// how long the reader waits to hear about that.
const HAND_OVER: Duration = Duration::from_secs(15);

#[derive(Debug, PartialEq)]
pub enum Opened {
    /// The game itself is up, not only its launcher.
    Ready,
    /// Something of it runs, but nothing says that the game is up.
    Running,
    /// Everything that was started has ended again.
    Ended,
    Unknown,
}

impl Opened {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Ready => "Title is open. Switch to its window.",
            Self::Running => "Title looks open. Switch to its window.",
            Self::Ended => "The game closed right after it started. Try again. If it keeps closing, import it again from the original download.",
            Self::Unknown => "Couldn’t confirm the title opened. Try Open again.",
        }
    }
}

/// Wait up to about 45 seconds, or longer on a slow computer. `pid` is what was started; if that
/// isn't known, it becomes the game's once it is found. `say` tells the reader what is going on.
pub async fn until_open(pid: &mut Option<u32>, game_path: &str, say: impl Fn(&str)) -> Opened {
    let started = Instant::now();
    let (mut last_seen, mut misses) = (started, 0);
    say("Waiting for the title window to appear…");
    for tick in 0..90 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        *pid = pid.or_else(|| host::find_pid_for_game(game_path));
        let running = host::title_is_running(*pid, game_path);
        let ready = host::title_appears_ready(*pid, game_path);
        if running {
            (last_seen, misses) = (Instant::now(), 0);
        } else {
            misses += 1;
        }
        if misses >= 4 && last_seen.elapsed() >= HAND_OVER {
            return Opened::Ended;
        }
        if tick % 4 == 0 {
            say(match (ready, running) {
                (true, _) => "Title is on screen…",
                (_, true) => "Loading the title. Waiting for the game window…",
                _ => "Starting…",
            });
        }
        let has_window = || {
            host::spawn_tree_has_window(*pid) || host::find_pids_for_game(game_path).into_iter().any(host::pid_has_window)
        };
        if ready && (started.elapsed() >= Duration::from_millis(1500) || has_window()) {
            // A launcher that is about to end can look like the game.
            for _ in 0..2 {
                tokio::time::sleep(Duration::from_millis(200)).await;
                if host::title_appears_ready(*pid, game_path) {
                    return Opened::Ready;
                }
            }
        }
    }
    if host::title_is_running(*pid, game_path) || host::title_appears_ready(*pid, game_path) {
        Opened::Running
    } else {
        Opened::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// Start it as `cores::host::spawn` does.
    fn start(command: &mut Command) -> Option<u32> {
        let mut child = command.spawn().unwrap();
        let pid = child.id();
        std::thread::spawn(move || child.wait());
        Some(pid)
    }

    #[tokio::test]
    async fn a_game_that_ends_at_once_is_reported_soon() {
        let folder = tempfile::tempdir().unwrap();
        let mut command = if cfg!(windows) { Command::new("cmd") } else { Command::new("sh") };
        command.args(if cfg!(windows) { ["/c", "exit 1"] } else { ["-c", "exit 1"] });
        let started = Instant::now();
        let opened = until_open(&mut start(&mut command), &folder.path().to_string_lossy(), |_| {}).await;
        assert_eq!(opened, Opened::Ended);
        assert!(started.elapsed() < Duration::from_secs(30), "{:?}", started.elapsed());
    }

    /// Some launchers end long before the game they start is up, more so on a slow computer.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_launcher_may_hand_over_to_its_game() {
        let folder = tempfile::tempdir().unwrap();
        let game = folder.path().join("Echo");
        // macOS sh can exec a different shell, losing the copied executable path.
        // On Linux a multicall sleep may exit when renamed. Keep sh alive with a trailing command.
        let program = if cfg!(target_os = "macos") { "/bin/sleep" } else { "/bin/sh" };
        std::fs::copy(program, &game).unwrap();
        // macOS kills a copy of its own programs unless it is signed again.
        #[cfg(target_os = "macos")]
        assert!(Command::new("codesign").args(["-f", "-s", "-"]).arg(&game).status().unwrap().success());
        let mut launcher = Command::new("sh");
        let script = if cfg!(target_os = "macos") {
            "(sleep 12; exec ./Echo 60) & exit 0"
        } else {
            "(sleep 12; exec ./Echo -c 'sleep 60; :') & exit 0"
        };
        launcher.args(["-c", script]).current_dir(folder.path());
        let place = folder.path().to_string_lossy().into_owned();
        let opened = until_open(&mut start(&mut launcher), &place, |_| {}).await;
        for pid in host::find_pids_for_game(&place) {
            #[cfg(not(target_os = "macos"))]
            Command::new("pkill").args(["-P", &pid.to_string()]).status().ok();
            Command::new("kill").arg(pid.to_string()).status().unwrap();
        }
        assert_eq!(opened, Opened::Ready);
    }
}
