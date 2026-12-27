//! Keep file ownership separate from editable title metadata.
#![allow(clippy::disallowed_methods, reason = "compares and copies whole installs the reader chose, by where they really are")]

use crate::{
    db::{self, Game},
    game_files::GameFiles,
    renpy_sdk, scanner,
};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// The SHA-256 of a file's contents.
pub fn digest(files: &GameFiles, path: &Path) -> std::io::Result<[u8; 32]> {
    use sha2::Digest;
    let (mut file, mut hash, mut buffer) = (files.open(path)?, sha2::Sha256::new(), vec![0; 1 << 16]);
    loop {
        match std::io::Read::read(&mut file, &mut buffer)? {
            0 => return Ok(hash.finalize().into()),
            read => hash.update(&buffer[..read]),
        }
    }
}

pub fn copy_folder(source: &Path, library: &Path) -> Result<PathBuf, String> {
    if !source.is_dir() {
        return Err("Choose a game folder to copy.".into());
    }
    let source = source.canonicalize().map_err(|e| e.to_string())?;
    fs::create_dir_all(library).map_err(|e| e.to_string())?;
    let library = library.canonicalize().map_err(|e| e.to_string())?;
    if library.starts_with(&source) {
        return Err("Choose a game folder that does not contain your library.".into());
    }
    let name = source
        .file_name()
        .ok_or("Choose a game folder.")?
        .to_string_lossy();
    let dest = scanner::unique_target_dir(&library, &name);
    renpy_sdk::copy_dir_recursive(&source, &dest)?;
    Ok(scanner::resolve_game_root(&dest))
}

pub fn record_owner(conn: &Connection, game: &Game) -> Result<(), String> {
    let path = if game.managed_install {
        Some(
            Path::new(&game.path)
                .canonicalize()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        None
    };
    conn.execute(
        "UPDATE games SET owned_install_path = ?1 WHERE id = ?2",
        rusqlite::params![path, game.id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

/// Every file of an install VNCove made, with its size and date, so that an update can tell what
/// has been added or changed since.
#[derive(Default, Serialize, Deserialize)]
struct Contents {
    folder: PathBuf,
    files: Files,
}
type Files = BTreeMap<String, (u64, u64)>;

fn note_path(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("installs").join(format!("{game_id}.json"))
}

fn contents(folder: &Path) -> Result<Files, String> {
    let mut files = Files::new();
    for entry in GameFiles::title(folder).walk(folder).map_err(|e| e.to_string())?.min_depth(1) {
        let entry = entry.map_err(|e| e.to_string())?;
        if entry.file_type().is_dir() {
            continue;
        }
        let meta = entry.metadata().map_err(|e| e.to_string())?;
        let date = meta.modified().ok().and_then(|date| date.duration_since(std::time::UNIX_EPOCH).ok());
        let name = entry.path().strip_prefix(folder).unwrap_or(entry.path());
        let name = name.to_str().map_or_else(|| format!("{name:?}"), str::to_owned);
        let name = if cfg!(windows) { name.replace('\\', "/") } else { name };
        files.insert(name, (meta.len(), date.map_or(0, |date| date.as_nanos() as u64)));
    }
    Ok(files)
}

fn save_note(app_data: &Path, game_id: &str, contents: &Contents) -> Result<(), String> {
    let (own, path) = (GameFiles::default().and(app_data), note_path(app_data, game_id));
    let text = serde_json::to_vec(contents).map_err(|e| e.to_string())?;
    own.create_dir_all(&app_data.join("installs")).and_then(|()| own.write(&path, &text)).map_err(|e| e.to_string())
}

fn noted(app_data: &Path, game_id: &str, folder: &Path) -> Option<Contents> {
    let text = GameFiles::default().and(app_data).read(&note_path(app_data, game_id)).ok()?;
    serde_json::from_slice::<Contents>(&text).ok().filter(|contents| contents.folder == folder)
}

/// Note what a title came with, before it can run for the first time.
pub fn note_files(app_data: &Path, game: &Game) -> Result<(), String> {
    let folder = PathBuf::from(&game.path);
    save_note(app_data, &game.id, &Contents { files: contents(&folder)?, folder })
}

pub fn forget_files(app_data: &Path, game_id: &str) {
    let _ = GameFiles::default().and(app_data).remove_file(&note_path(app_data, game_id));
}

/// All files of a title by their paths in it, and whether each was added or changed since VNCove
/// installed it. Fails if it can't know.
pub fn files_now(app_data: &Path, game_id: &str, folder: &Path) -> Result<Vec<(String, bool)>, String> {
    let known = noted(app_data, game_id, folder).ok_or("VNCove has no list of the files it came with.")?;
    let now = contents(folder)?;
    Ok(now.into_iter().map(|(name, file)| { let changed = known.files.get(&name) != Some(&file); (name, changed) }).collect())
}

/// Make a change of VNCove's own in an install, which doesn't count as one of the reader's. If that
/// can't be noted, it counts as one, and the next update only keeps more than it has to. Also says
/// whether anything is different now.
pub fn edit<T>(app_data: &Path, game_id: &str, folder: &Path, change: impl FnOnce() -> T) -> (T, bool) {
    let before = contents(folder);
    let result = change();
    let (Ok(before), Ok(after)) = (before, contents(folder)) else { return (result, true) };
    let changed: Vec<_> = after.iter().filter(|(name, file)| before.get(*name) != Some(file)).collect();
    if let Some(mut known) = noted(app_data, game_id, folder).filter(|_| !changed.is_empty()) {
        known.files.extend(changed.into_iter().map(|(name, file)| (name.clone(), *file)));
        let _ = save_note(app_data, game_id, &known);
    }
    (result, before != after)
}

pub fn add(conn: &Connection, game: &Game) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    db::add_game(&tx, game).map_err(|e| e.to_string())?;
    record_owner(&tx, game)?;
    tx.commit().map_err(|e| e.to_string())
}

pub fn owned(conn: &Connection, game: &Game) -> Result<bool, String> {
    if !game.managed_install {
        return Ok(false);
    }
    let path: Option<String> = conn
        .query_row(
            "SELECT owned_install_path FROM games WHERE id = ?1",
            [&game.id],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    Ok(path.is_some_and(|p| {
        Path::new(&game.path)
            .canonicalize()
            .is_ok_and(|root| root == Path::new(&p))
    }))
}

pub fn overlaps(root: &Path, other: &Path) -> bool {
    let a = root.canonicalize().unwrap_or_else(|_| root.to_owned());
    let b = other.canonicalize().unwrap_or_else(|_| other.to_owned());
    a.starts_with(&b) || b.starts_with(&a)
}

pub fn check_exclusive(root: &Path, id: &str, games: &[Game]) -> Result<(), String> {
    if let Some(other) = games
        .iter()
        .find(|g| g.id != id && overlaps(root, Path::new(&g.path)))
    {
        return Err(format!(
            "{} shares this install. Remove just the library entry to keep shared files.",
            other.title
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_independent_and_library_recursion_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let src = temp.path().join("Original");
        let lib = temp.path().join("Library");
        fs::create_dir_all(src.join("game")).unwrap();
        fs::write(src.join("game/script.rpy"), "label start:").unwrap();
        assert!(copy_folder(temp.path(), &lib).is_err());
        let first = copy_folder(&src, &lib).unwrap();
        let second = copy_folder(&src, &lib).unwrap();
        fs::remove_dir_all(src).unwrap();
        assert!(!overlaps(&first, &second));
        assert!(overlaps(&first, &lib));
        assert!(first.join("game/script.rpy").is_file());
        assert!(second.join("game/script.rpy").is_file());
    }

    #[test]
    fn a_copied_title_keeps_the_dates_of_its_saves() {
        let temp = tempfile::tempdir().unwrap();
        let save = temp.path().join("Title/game/saves/1-1-LT1.save");
        fs::create_dir_all(save.parent().unwrap()).unwrap();
        fs::write(&save, "progress").unwrap();
        fs::write(temp.path().join("Title/game/script.rpy"), "label start:").unwrap();
        let date = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        fs::File::options().write(true).open(&save).unwrap().set_modified(date).unwrap();
        let copy = copy_folder(&temp.path().join("Title"), &temp.path().join("Library")).unwrap();
        assert_eq!(fs::metadata(copy.join("game/saves/1-1-LT1.save")).unwrap().modified().unwrap(), date);
    }

    #[test]
    fn neither_private_notes_nor_a_managed_flag_grant_ownership() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("linked");
        fs::create_dir_all(root.join("game")).unwrap();
        fs::write(root.join("game/script.rpy"), "label start:").unwrap();
        let conn = db::init_db(tmp.path()).unwrap();
        let mut game = crate::new_game_from_import(&root, None, None, &Default::default()).unwrap();
        game.notes = Some("Game build missing. Download the game files".into());
        game.managed_install = true;
        db::add_game(&conn, &game).unwrap();
        let mut game = db::get_game(&conn, &game.id).unwrap().unwrap();
        assert!(!game.missing_build);
        assert!(!owned(&conn, &game).unwrap());
        record_owner(&conn, &game).unwrap();
        assert!(owned(&conn, &game).unwrap());
        game.missing_build = true;
        game.notes = None;
        db::update_game(&conn, &game).unwrap();
        assert!(
            db::get_game(&conn, &game.id)
                .unwrap()
                .unwrap()
                .missing_build
        );
        game.path = tmp.path().to_string_lossy().into_owned();
        assert!(!owned(&conn, &game).unwrap());
        assert!(check_exclusive(&root, "another", &[game]).is_err());
    }

    #[test]
    fn corrupt_archive_is_rejected_at_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let zip = tmp.path().join("bad.zip");
        fs::write(&zip, b"broken").unwrap();
        assert!(crate::analyze_path(&zip).unwrap_err().contains("damaged"));
    }
}
