//! One thing at a time for each title.
//!
//! Checking a title's files and starting it only works out if nothing changes them in between. So
//! whoever opens, changes, restores or removes a title holds its lock, and a contained game counts as
//! open until the supervisor has stopped the last of what it started. Both are locks of the system on
//! files in VNCove's data: they hold between several VNCoves too, and end with their process.

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::game_files::GameFiles;

/// Long enough for whatever another part of VNCove does with most titles.
const PATIENCE: Duration = Duration::from_secs(30);
/// A game's supervisor ends shortly after the game, so a title that was just closed may still be marked.
const CLOSING: Duration = Duration::from_secs(1);

/// Held until it is dropped.
#[must_use]
#[derive(Debug)]
pub struct TitleLock(File);

impl Drop for TitleLock {
    fn drop(&mut self) {
        // Closing the file isn't enough: a process that VNCove is just starting still has it open.
        let _ = self.0.unlock();
    }
}

fn failed(e: impl std::fmt::Display) -> String {
    format!("VNCove couldn’t reserve this title. {e}")
}

#[allow(clippy::disallowed_methods, reason = "VNCove’s own file, in a folder no game can reach")]
fn file(app_data: &Path, game_id: &str, kind: &str) -> Result<File, String> {
    let folder = app_data.join("locks");
    GameFiles::default().and(app_data).create_dir_all(&folder).map_err(failed)?;
    let path = folder.join(format!("{game_id}.{kind}"));
    if path.parent() != Some(&folder) {
        return Err(failed("Its ID isn’t valid."));
    }
    File::options().read(true).write(true).create(true).truncate(false).open(path).map_err(failed)
}

/// Lock a file unless something else has.
fn lock(file: File) -> Result<Option<TitleLock>, String> {
    match file.try_lock() {
        Ok(()) => Ok(Some(TitleLock(file))),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(failed(e)),
    }
}

/// Have the title to oneself. Waits a little for whoever else has it.
pub fn hold(app_data: &Path, game_id: &str) -> Result<TitleLock, String> {
    hold_within(app_data, game_id, PATIENCE)
}

fn hold_within(app_data: &Path, game_id: &str, patience: Duration) -> Result<TitleLock, String> {
    let busy = "VNCove is still busy with this title. Try again in a moment.";
    lock_within(app_data, game_id, "lock", patience)?.ok_or_else(|| busy.into())
}

fn lock_within(app_data: &Path, game_id: &str, kind: &str, patience: Duration) -> Result<Option<TitleLock>, String> {
    let start = Instant::now();
    loop {
        let found = lock(file(app_data, game_id, kind)?)?;
        if found.is_some() || start.elapsed() >= patience {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Refuse while a contained game of this title, or anything it started, is still there.
pub fn require_closed(app_data: &Path, game_id: &str) -> Result<(), String> {
    mark_open(app_data, game_id).map(drop)
}

/// Count the title as open for as long as the result is kept. Refused if it already is.
pub fn mark_open(app_data: &Path, game_id: &str) -> Result<TitleLock, String> {
    lock_within(app_data, game_id, "open", CLOSING)?.ok_or_else(|| "Close the game first.".into())
}

/// Keep the folder for downloads as it is. Any number of downloads can at once.
pub fn use_downloads(app_data: &Path) -> Result<TitleLock, String> {
    let file = file(app_data, "downloads", "in-use")?;
    file.lock_shared().map_err(failed)?;
    Ok(TitleLock(file))
}

/// Have the folder for downloads to oneself, unless something is being downloaded.
pub fn have_downloads_alone(app_data: &Path) -> Result<Option<TitleLock>, String> {
    lock(file(app_data, "downloads", "in-use")?)
}

/// The folder of VNCove's data and the title's ID that a sandbox's folder belongs to.
pub fn of_sandbox(root: &Path) -> Option<(PathBuf, &str)> {
    let sandboxes = root.parent().filter(|dir| dir.ends_with("sandboxes"))?;
    Some((sandboxes.parent()?.to_path_buf(), root.file_name()?.to_str()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_at_a_time_has_a_title() {
        let dir = tempfile::tempdir().unwrap();
        let first = hold(dir.path(), "a").unwrap();
        let busy = hold_within(dir.path(), "a", Duration::from_millis(60)).unwrap_err();
        assert!(busy.contains("still busy"), "{busy}");
        drop(hold_within(dir.path(), "b", Duration::ZERO).unwrap());
        drop(first);
        drop(hold_within(dir.path(), "a", Duration::ZERO).unwrap());
    }

    #[test]
    fn a_title_that_is_just_closing_can_be_opened_again() {
        let dir = tempfile::tempdir().unwrap();
        let game = mark_open(dir.path(), "a").unwrap();
        assert_eq!(require_closed(dir.path(), "a"), Err("Close the game first.".into()));
        std::thread::scope(|scope| {
            let next = scope.spawn(|| mark_open(dir.path(), "a").map(drop));
            std::thread::sleep(Duration::from_millis(200));
            drop(game);
            assert_eq!(next.join().unwrap(), Ok(()));
        });
    }

    #[test]
    fn whoever_waits_gets_it_next() {
        let dir = tempfile::tempdir().unwrap();
        let first = hold(dir.path(), "a").unwrap();
        std::thread::scope(|scope| {
            let next = scope.spawn(|| hold(dir.path(), "a").map(drop));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!next.is_finished());
            drop(first);
            next.join().unwrap().unwrap();
        });
    }

    #[test]
    fn an_open_title_is_open_until_its_mark_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        require_closed(dir.path(), "a").unwrap();
        let open = mark_open(dir.path(), "a").unwrap();
        assert!(require_closed(dir.path(), "a").is_err() && mark_open(dir.path(), "a").is_err());
        drop(hold_within(dir.path(), "a", Duration::ZERO).unwrap());
        drop(open);
        require_closed(dir.path(), "a").unwrap();
    }

    #[test]
    fn a_strange_id_locks_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert!(hold(dir.path(), "../a").is_err());
        assert_eq!(of_sandbox(Path::new("/data/sandboxes/a")), Some(("/data".into(), "a")));
        assert_eq!(of_sandbox(Path::new("/data/other/a")), None);
    }
}
