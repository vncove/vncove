//! Per-backup provenance stays local. A portable ZIP must never choose a host path.
use super::*;
use crate::db::Game;
use std::fs::File;
use std::io::{self, Read};
use crate::game_files::Staged;

/// Fail if a game could have made any save folder of this title a link to somewhere else.
pub fn check_save_folders(game: &Game, app_data: &Path) -> Result<(), String> {
    let mut places = places(game, app_data);
    places.dirs.push(Path::new(&game.path).join("game").join("saves"));
    places.dirs.iter().try_for_each(|dir| places.files.check_save_folder(dir))
}

pub(super) fn file_name(path: &Path) -> Result<&str, String> {
    path.file_name()
        .and_then(|s| s.to_str())
        .ok_or_else(|| format!("Invalid filename: {}", path.display()))
}

/// Stage a file whose contents are safely on disk, so that publishing it never truncates the
/// previous file on failure. Creates its folder.
pub(super) fn stage(files: &GameFiles, input: impl Read, dst: &Path) -> Result<Staged, String> {
    let dir = dst.parent().ok_or("Invalid destination")?;
    files.create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    files.stage(dst, fill(input, File::sync_all)).map_err(|e| e.to_string())
}

/// Hand a file to the drive. On a Mac, the drive may still hold it in its cache until a `sync_all`
/// of any file, which takes much longer. After many of these, one of those is enough.
fn sync_soon(file: &File) -> io::Result<()> {
    #[cfg(target_os = "macos")]
    // SAFETY: the descriptor belongs to `file`, which is open.
    return if unsafe { libc::fsync(std::os::fd::AsRawFd::as_raw_fd(file)) } == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    #[cfg(not(target_os = "macos"))]
    file.sync_all()
}

/// Stage under a name the caller has already recorded. Fails if anything has that name.
pub(super) fn stage_as(files: &GameFiles, input: impl Read, path: &Path) -> Result<Staged, String> {
    files.stage_as(path, fill(input, File::sync_all)).map_err(|e| e.to_string())
}

fn fill(mut input: impl Read, sync: fn(&File) -> io::Result<()>) -> impl FnOnce(&mut File) -> io::Result<()> {
    move |staged| {
        io::copy(&mut input, staged)?;
        sync(staged)
    }
}

/// Stage a copy of a file, with its date.
fn stage_copy(files: &GameFiles, src: &Path, dst: &Path) -> Result<Staged, String> {
    let input = files.open(src).map_err(|e| format!("{}: {e}", src.display()))?;
    let date = input.metadata().and_then(|meta| meta.modified()).map_err(|e| e.to_string())?;
    let staged = stage(files, input, dst)?;
    staged.as_file().set_modified(date).map_err(|e| format!("Couldn’t keep the date of {}: {e}", src.display()))?;
    Ok(staged)
}

/// Copy a file with its date, in place of whatever is there.
pub(super) fn copy_over(files: &GameFiles, src: &Path, dst: &Path) -> Result<(), String> {
    stage_copy(files, src, dst)?.persist(dst).map(drop).map_err(|e| format!("{}: {e}", dst.display()))
}

/// Copy a file with its date, unless something is there already. Says whether it copied.
pub(super) fn copy_new(files: &GameFiles, src: &Path, dst: &Path) -> Result<bool, String> {
    match stage_copy(files, src, dst)?.persist_noclobber(dst) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(format!("{}: {e}", dst.display())),
    }
}

pub(super) fn same_file_contents(files: &GameFiles, a: &Path, b: &Path) -> Result<bool, String> {
    let compare = || {
        let (mut first, mut second) = (files.open(a)?, files.open(b)?);
        Ok(first.metadata()?.len() == second.metadata()?.len() && equal_streams(&mut first, &mut second)?)
    };
    compare().map_err(|e: io::Error| e.to_string())
}

pub(super) fn origin_path(backup: &Path) -> Option<PathBuf> {
    Some(backup.parent()?.join(".origins").join(backup.file_name()?))
}

/// Where a backup came from: the folder itself, on this computer, and the same in terms that still
/// hold after an update, a switch of the sandbox or on another computer.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(super) struct Origin {
    pub folder: Option<PathBuf>,
    pub place: Option<Place>,
    /// What the file was called, if its backup can't be called that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Whether this system can have a file or folder of this name, and nowhere but where it is put.
pub(super) fn is_name_here(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\0'])
        && !(cfg!(windows) && (name.contains('\\') || !crate::scanner::windows_keeps_name(name)))
}

/// A name for the backup of a file, and the file's own name if that one differs.
pub(super) fn name_backup(prefix: &str, name: &str) -> (String, Option<String>) {
    const LONGEST: usize = 240;
    let mut plain: String = name.chars().map(|c| if "<>:\"/\\|?*".contains(c) || c.is_control() { '_' } else { c }).collect();
    if plain.starts_with('.') {
        plain.replace_range(..1, "_");
    }
    let room = LONGEST - prefix.len();
    if plain.len() > room {
        let kind = plain.rfind('.').map_or("", |dot| &plain[dot..]);
        let kind = if kind.len() > 20 { String::new() } else { kind.to_owned() };
        let end = (0..=room - kind.len()).rev().find(|end| plain.is_char_boundary(*end)).unwrap_or(0);
        plain = plain[..end].to_owned() + &kind;
    }
    // Windows would drop these.
    if plain.ends_with(['.', ' ']) {
        plain.replace_range(plain.len() - 1.., "_");
    }
    let own = (plain != name).then(|| name.to_owned());
    (format!("{prefix}_{plain}"), own)
}

/// What the file that a backup is a copy of was called.
pub(super) fn backed_up_name(backup: &Path) -> Result<String, String> {
    match backup_origin(backup).and_then(|origin| origin.name) {
        Some(name) if is_name_here(&name) => Ok(name),
        Some(_) => Err("Invalid backup filename.".into()),
        None => original_name(file_name(backup)?).map(str::to_owned),
    }
}

pub(super) fn backup_origin(backup: &Path) -> Option<Origin> {
    let own = GameFiles::default().and(backup.parent()?);
    let text = own.read(&origin_path(backup)?).ok()?;
    let only_folder = || Some(Origin { folder: Some(serde_json::from_slice(&text).ok()?), ..Origin::default() });
    serde_json::from_slice(&text).ok().or_else(only_folder)
}

/// Note where a backup comes from, before the backup itself is there.
pub(super) fn note_origin(files: &GameFiles, backup: &Path, origin: &Origin) -> Result<PathBuf, String> {
    let note = origin_path(backup).ok_or("Backup folder missing")?;
    let text = serde_json::to_vec(origin).map_err(|e| e.to_string())?;
    stage(files, &text[..], &note)?.persist(&note).map_err(|e| e.to_string())?;
    Ok(note)
}

pub fn backup_save(files: &GameFiles, save_path: &Path, backup_dir: &Path) -> Result<PathBuf, String> {
    let folder = save_path.parent().ok_or("Save folder missing")?;
    let folder = files.real(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    keep_backup(files, save_path, &Origin { folder: Some(folder), ..Origin::default() }, backup_dir)
}

/// Add many files to a title's backups at once. If one fails, none is added.
pub(super) fn keep_backups(files: &GameFiles, saves: &[(PathBuf, Origin)], backup_dir: &Path) -> Result<(), String> {
    let files = files.clone().and(backup_dir);
    files.create_dir_all(&backup_dir.join(".origins")).map_err(|e| e.to_string())?;
    let copy = |(save, origin): &(PathBuf, Origin)| {
        let (name, own) = name_backup(&format!("local-{}", uuid::Uuid::new_v4().simple()), file_name(save)?);
        let backup = backup_dir.join(name);
        let note = origin_path(&backup).ok_or("Backup folder missing")?;
        let text = serde_json::to_vec(&Origin { name: own, ..origin.clone() }).map_err(|e| e.to_string())?;
        let copied = || -> io::Result<()> {
            let input = files.open(save)?;
            let date = input.metadata()?.modified()?;
            files.stage(&note, fill(&text[..], sync_soon))?.persist(&note)?;
            let staged = files.stage(&backup, fill(input, sync_soon))?;
            staged.as_file().set_modified(date)?;
            staged.persist_noclobber(&backup).map(drop)
        };
        copied().map(|()| backup.clone()).map_err(|e| {
            let _ = files.remove_file(&note);
            format!("{}: {e}", save.display())
        })
    };
    let made: Vec<Result<PathBuf, String>> = std::thread::scope(|scope| {
        let share = saves.len().div_ceil(16).max(1);
        let threads: Vec<_> = saves.chunks(share).map(|saves| scope.spawn(|| saves.iter().map(copy).collect::<Vec<_>>())).collect();
        threads.into_iter().flat_map(|thread| thread.join().unwrap_or_else(|_| vec![Err("A backup failed.".into())])).collect()
    });
    let settled = || -> Result<(), String> {
        let last = made.iter().map(|made| made.as_ref().map_err(String::clone)).collect::<Result<Vec<_>, _>>()?.pop();
        // Windows and Linux have done this for each file, and `sync_drive` does it for the folders.
        if let Some(last) = last.filter(|_| cfg!(target_os = "macos")) {
            files.open(last).and_then(|file| file.sync_all()).map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    settled().inspect_err(|_| {
        for backup in made.iter().flatten() {
            let _ = files.remove_file(backup);
            let _ = origin_path(backup).map(|note| files.remove_file(&note));
        }
    })
}

/// Add a save to a title's backups, to be restored to `origin`.
pub(super) fn keep_backup(
    files: &GameFiles,
    save_path: &Path,
    origin: &Origin,
    backup_dir: &Path,
) -> Result<PathBuf, String> {
    let (name, own) = name_backup(&format!("local-{}", uuid::Uuid::new_v4().simple()), file_name(save_path)?);
    let backup = backup_dir.join(name);
    let files = files.clone().and(backup_dir);
    let note = note_origin(&files, &backup, &Origin { name: own, ..origin.clone() })?;
    // Its date says when it was backed up.
    let copied = files.open(save_path).map_err(|e| format!("{}: {e}", save_path.display()))
        .and_then(|input| stage(&files, input, &backup)?.persist_noclobber(&backup).map_err(|e| e.to_string()));
    match copied {
        Ok(_) => Ok(backup),
        Err(e) => {
            let _ = files.remove_file(&note);
            Err(e)
        }
    }
}

pub(super) fn original_name(name: &str) -> Result<&str, String> {
    let original = name.split_once('_').map_or(name, |(_, n)| n);
    if original.is_empty() || original.starts_with('.') || original.contains(['/', '\\', ':', '\0']) || !is_name_here(original)
    {
        return Err("Invalid backup filename.".into());
    }
    Ok(original)
}

/// Put a backup back for the reader, once the game is closed.
pub fn restore_backup(backup: &Path, game: &Game, app_data: &Path) -> Result<(), String> {
    let is_left = matches!(backup_origin(backup), Some(Origin { place: Some(Place::Left(_)), .. }));
    if game.engine == "renpy" && !is_left {
        return history::restore_backup(game, app_data, backup);
    }
    history::require_closed(game)?;
    restore_game_save(backup, game, app_data)
}

/// Put a backup back where it came from. What it replaces becomes a backup first.
pub fn restore_game_save(backup: &Path, game: &Game, app_data: &Path) -> Result<(), String> {
    check_save_folders(game, app_data)?;
    let places = places(game, app_data);
    let backups = game_backup_dir(app_data, &game.id);
    let files = places.files.clone().and(&backups);
    let save = places.origin_of(backup)?;
    if files.exists(&save) && !same_file_contents(&files, backup, &save)? {
        places.back_up(&save, &backups)?;
    }
    restore_to(&files, backup, &save)
}

pub fn restore_save(files: &GameFiles, backup_path: &Path, save_dir: &Path) -> Result<(), String> {
    restore_to(files, backup_path, &save_dir.join(backed_up_name(backup_path)?))
}

fn restore_to(files: &GameFiles, backup: &Path, save: &Path) -> Result<(), String> {
    let input = files.open(backup).map_err(|e| e.to_string())?;
    stage(files, input, save)?.persist(save).map_err(|e| format!("{}: {e}", save.display()))?;
    Ok(())
}
