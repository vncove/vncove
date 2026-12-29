//! The only way VNCove touches files a game controls: a title's install folder and its sandbox.
//!
//! VNCove runs with the reader's full rights and a game doesn't, so a game (or the archive it came
//! in) could leave a link where VNCove will read, write or delete, and have VNCove reach a file
//! the game can't. Everything here is therefore bound to whole folders the reader or VNCove chose,
//! never to one inside them that the game chose, and refuses symbolic links and Windows junctions
//! at every level below that, whether or not they lead anywhere.
//!
//! `clippy.toml` bans the direct `std::fs` calls, so a new one needs a stated reason.
#![allow(clippy::disallowed_methods, reason = "this is where the direct calls belong")]

use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use walkdir::WalkDir;

mod folder;
use folder::Folder;
#[cfg(test)]
pub use folder::cut_short;
pub use folder::Staged;

/// The folders VNCove may work in on a title's behalf. Every path given to it has to lie in one.
#[derive(Clone, Debug, Default)]
pub struct GameFiles {
    roots: Vec<Root>,
}

#[derive(Clone, Debug)]
struct Root {
    folder: PathBuf,
    /// Checking starts below this folder: `folder` itself, or one above it that no game can change.
    trusted: PathBuf,
    /// Where `trusted` really is. Links above a title are the reader's own and are followed.
    real: OnceLock<PathBuf>,
}

impl Root {
    fn new(folder: &Path, trusted: &Path) -> Self {
        Self { folder: folder.to_path_buf(), trusted: trusted.to_path_buf(), real: OnceLock::new() }
    }

    fn real(&self) -> io::Result<&Path> {
        if self.real.get().is_none() {
            let _ = self.real.set(self.trusted.canonicalize()?);
        }
        Ok(self.real.get().expect("just set"))
    }

    /// Open the folder that these steps lead to, unless one is a link.
    fn enter(&self, names: &[&OsStr]) -> io::Result<Folder> {
        names.iter().try_fold(Folder::open(&self.trusted)?, |at, name| at.enter(name))
    }

    /// `path` from `trusted` on, when it lies in `folder`.
    fn inner(&self, path: &Path) -> Option<PathBuf> {
        let own = self.folder.strip_prefix(&self.trusted).ok()?;
        let inner = path
            .strip_prefix(&self.trusted)
            .ok()
            .or_else(|| self.real().ok().and_then(|real| path.strip_prefix(real).ok()))?;
        inner.starts_with(own).then(|| inner.to_path_buf())
    }
}

/// Something in a folder that is not a link.
pub struct Item {
    entry: fs::DirEntry,
    kind: fs::FileType,
}

impl Item {
    pub fn path(&self) -> PathBuf {
        self.entry.path()
    }

    pub fn name(&self) -> String {
        self.entry.file_name().to_string_lossy().into_owned()
    }

    pub fn is_dir(&self) -> bool {
        self.kind.is_dir()
    }

    pub fn is_file(&self) -> bool {
        self.kind.is_file()
    }

    pub fn metadata(&self) -> io::Result<fs::Metadata> {
        self.entry.metadata()
    }
}

/// Whether this is one of the small files that macOS leaves beside others on drives of other systems
/// and in archives, such as `._Title.sh`. It has the ending of the other file, but none of its content.
pub fn is_mac_leftover(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("._"))
}

/// What a folder holds.
pub struct Listing {
    pub items: Vec<Item>,
    pub links: Vec<PathBuf>,
    /// The system can fail to say what some of it is.
    pub is_whole: bool,
}

fn refused(path: &Path, why: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, format!("“{}” {why}", path.display()))
}

impl GameFiles {
    /// A title's install folder. A title can also be a single program, which stands for the
    /// folder it is in.
    pub fn title(game_path: &Path) -> Self {
        Self::default().and(&title_folder(game_path))
    }

    /// A title's sandbox. The folder has VNCove's name for the title, so a link in its place is
    /// refused too.
    pub fn sandbox(app_data: &Path, game_id: &str) -> Self {
        let folder = crate::sandbox::sandbox_root(app_data, game_id);
        let trusted = folder.parent().unwrap_or(app_data).to_path_buf();
        Self { roots: vec![Root::new(&folder, &trusted)] }
    }

    /// VNCove's folder for a title's private copy, with the same care as a sandbox.
    pub fn private_copy(app_data: &Path, game_id: &str) -> Self {
        let trusted = app_data.join("copies");
        Self { roots: vec![Root::new(&trusted.join(game_id), &trusted)] }
    }

    /// Also allow `folder`, which the reader or VNCove chose. Never pass one a game named.
    pub fn and(mut self, folder: &Path) -> Self {
        self.roots.push(Root::new(folder, folder));
        self
    }

    pub fn and_all(mut self, other: Self) -> Self {
        self.roots.extend(other.roots);
        self
    }

    /// The outermost folder that holds `path`, and the rest of the way there.
    fn place(&self, path: &Path) -> io::Result<(&Root, PathBuf)> {
        self.roots
            .iter()
            .filter_map(|root| Some((root, root.inner(path)?)))
            .max_by_key(|(_, inner)| inner.components().count())
            .ok_or_else(|| refused(path, "is outside the title’s folders"))
    }

    /// Whether `path` is inside one of these folders by name.
    pub fn holds(&self, path: &Path) -> bool {
        self.place(path).is_ok()
    }

    /// Refuse a path outside the title, or with a link in it. What doesn't exist yet is fine.
    pub fn check(&self, path: &Path) -> io::Result<()> {
        let (root, inner) = self.place(path)?;
        let mut at = root.trusted.clone();
        for name in plain_names(path, &inner)? {
            at.push(name);
            crate::steps::count();
            match fs::symlink_metadata(&at) {
                Ok(meta) if meta.file_type().is_symlink() => {
                    return Err(refused(&at, "is a link, and a game could have made it"));
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// `check`, with a message that tells the reader what to do about a save folder.
    pub fn check_save_folder(&self, dir: &Path) -> Result<(), String> {
        self.check(dir).map_err(|_| {
            format!(
                "VNCove won’t use the save folder “{}”, because it’s a link to another place and a game could \
                 have made it. To go on, replace the link with a real folder and move your saves into it. \
                 No files changed.",
                dir.display()
            )
        })
    }

    /// The one name of a file or folder that exists, whatever links of the reader's lead to the title.
    pub fn real(&self, path: &Path) -> io::Result<PathBuf> {
        self.metadata(path)?;
        path.canonicalize()
    }

    /// `path` as lists of the folders from `root` on name it. Many drives take other spellings too.
    pub fn own_name(&self, root: &Path, path: &Path) -> io::Result<PathBuf> {
        let (real, real_root) = (self.real(path)?, self.real(root)?);
        real.strip_prefix(real_root).map(|way| root.join(way)).map_err(|_| refused(path, "is outside the title’s folders"))
    }

    /// Open a folder of the title. No step on the way there may be a link.
    fn folder(&self, dir: &Path) -> io::Result<Folder> {
        crate::steps::count();
        let (root, inner) = self.place(dir)?;
        root.enter(&plain_names(dir, &inner)?)
    }

    /// The open folder that `path` is in, and the name it has there.
    fn parent(&self, path: &Path) -> io::Result<(Folder, OsString)> {
        let (root, inner) = self.place(path)?;
        match plain_names(path, &inner)?.split_last() {
            Some((name, above)) => Ok((root.enter(above)?, name.into())),
            None => Err(refused(path, "is a whole folder of the title")),
        }
    }

    pub fn metadata(&self, path: &Path) -> io::Result<fs::Metadata> {
        self.check(path)?;
        if self.is_readers_own(path) { fs::metadata(path) } else { fs::symlink_metadata(path) }
    }

    /// Whether `path` is where checking starts, so that a link there is the reader's.
    fn is_readers_own(&self, path: &Path) -> bool {
        self.place(path).is_ok_and(|(_, inner)| inner.as_os_str().is_empty())
    }

    pub fn exists(&self, path: &Path) -> bool {
        self.metadata(path).is_ok()
    }

    pub fn is_dir(&self, path: &Path) -> bool {
        self.metadata(path).is_ok_and(|m| m.is_dir())
    }

    pub fn is_file(&self, path: &Path) -> bool {
        self.metadata(path).is_ok_and(|m| m.is_file())
    }

    /// Open a normal file for reading. A game that is running could swap a folder for a link
    /// between the check and the opening, so where the opened file really is decides.
    pub fn open(&self, path: &Path) -> io::Result<File> {
        self.open_as(path, File::options().read(true))
    }

    fn open_as(&self, path: &Path, options: &mut fs::OpenOptions) -> io::Result<File> {
        self.check(path)?;
        // Without O_NONBLOCK, opening a pipe would wait for ever.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(options, libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path)?;
        if !file.metadata()?.is_file() {
            return Err(refused(path, "isn’t a normal file"));
        }
        self.confirm(path, &file)?;
        Ok(file)
    }

    /// Whether what was opened as `path` lies in the title.
    fn confirm(&self, path: &Path, opened: &File) -> io::Result<()> {
        let (root, _) = self.place(path)?;
        let own = root.folder.strip_prefix(&root.trusted).unwrap_or(Path::new(""));
        if real_path(opened)?.starts_with(root.real()?.join(own)) {
            Ok(())
        } else {
            Err(refused(path, "leads out of the title’s folders"))
        }
    }

    pub fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.open(path)?.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    pub fn read_to_string(&self, path: &Path) -> io::Result<String> {
        let mut text = String::new();
        self.open(path)?.read_to_string(&mut text)?;
        Ok(text)
    }

    /// A file that is small in any real game, or nothing if this one isn't. For titles and the like,
    /// which aren't worth filling the memory for.
    pub fn read_small(&self, path: &Path) -> Option<Vec<u8>> {
        crate::scanner::read_capped(self.open(path).ok()?, 4 * 1024 * 1024)
    }

    /// What a folder holds, without its links. These are only names: whatever is done with one is
    /// checked again.
    pub fn list(&self, dir: &Path) -> io::Result<Vec<Item>> {
        self.list_known(dir).map(|listing| listing.items)
    }

    /// `list`, with what it leaves out.
    pub fn list_known(&self, dir: &Path) -> io::Result<Listing> {
        let _open = self.folder(dir)?;
        let mut listing = Listing { items: Vec::new(), links: Vec::new(), is_whole: true };
        for entry in fs::read_dir(dir)? {
            match entry.and_then(|entry| Ok(Item { kind: entry.file_type()?, entry })) {
                Ok(item) if item.kind.is_symlink() => listing.links.push(item.path()),
                Ok(item) => listing.items.push(item),
                Err(_) => listing.is_whole = false,
            }
        }
        self.check(dir)?;
        Ok(listing)
    }

    /// Where a link inside `root`, one of the title's folders, leads in it. Each step is looked at by
    /// itself and nothing is opened, so this never leaves `root`. A link that would is refused, and
    /// so is one that takes more than `steps`, which counts down.
    pub fn leads_to(&self, root: &Path, link: &Path, steps: &mut usize) -> io::Result<PathBuf> {
        self.check(root)?;
        let mut at = root.to_path_buf();
        // The rest of the way, with the next step last.
        let mut way: Vec<PathBuf> = Vec::new();
        let mut add = |way: &mut Vec<PathBuf>, more: &Path| {
            let left = steps.checked_sub(more.components().count());
            *steps = left.unwrap_or(0);
            left.ok_or_else(|| refused(link, "leads too far"))?;
            way.extend(more.components().rev().map(|step| step.as_os_str().into()));
            io::Result::Ok(())
        };
        add(&mut way, link.strip_prefix(root).map_err(|_| refused(link, "is outside the title’s folders"))?)?;
        while let Some(step) = way.pop() {
            match step.components().next() {
                Some(Component::CurDir) | None => {}
                Some(Component::ParentDir) if at != root => {
                    at.pop();
                }
                Some(Component::Normal(name)) if is_one_name(name) => {
                    at.push(name);
                    let kind = fs::symlink_metadata(&at)?.file_type();
                    if kind.is_symlink() {
                        add(&mut way, &fs::read_link(&at)?)?;
                        at.pop();
                    } else if !kind.is_dir() && !(kind.is_file() && way.is_empty()) {
                        return Err(refused(link, "leads to something else"));
                    }
                }
                _ => return Err(refused(link, "leads out of the title’s folders")),
            }
        }
        Ok(at)
    }

    /// `list`, or nothing for a folder that is missing or refused.
    pub fn items(&self, dir: &Path) -> Vec<Item> {
        self.list(dir).unwrap_or_default()
    }

    /// Walk a folder without following links. The links themselves are still among the entries.
    pub fn walk(&self, dir: &Path) -> io::Result<WalkDir> {
        self.metadata(dir)?;
        Ok(WalkDir::new(dir).follow_links(false).follow_root_links(self.is_readers_own(dir)))
    }

    /// Every normal file under `dir`; none for a folder that is missing or refused.
    pub fn files(&self, dir: &Path) -> impl Iterator<Item = walkdir::DirEntry> {
        self.walk(dir).ok().into_iter().flatten().flatten().filter(|e| e.file_type().is_file())
    }

    /// How many bytes the files under `dir` hold.
    pub fn size(&self, dir: &Path) -> u64 {
        self.files(dir).filter_map(|e| e.metadata().ok()).map(|m| m.len()).fold(0, u64::saturating_add)
    }

    pub fn create_dir_all(&self, dir: &Path) -> io::Result<()> {
        let (root, inner) = self.place(dir)?;
        // Up to here the folders are the reader's or VNCove's.
        fs::create_dir_all(&root.trusted)?;
        let mut at = Folder::open(&root.trusted)?;
        for name in plain_names(dir, &inner)? {
            match at.make(name) {
                Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e),
                _ => at = at.enter(name)?,
            }
        }
        Ok(())
    }

    /// Write a whole file, in place of whatever is there. A link in its place is replaced, not
    /// followed. The folder has to exist.
    pub fn write(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let staged = self.stage(path, |file| file.write_all(bytes))?;
        staged.persist(path).map(drop)
    }

    /// Copy a file, such as a save, with its date. Both ends have to lie in the title's folders,
    /// or in one added with `and`.
    pub fn copy(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.stage_copy(from, to)?.persist(to).map(drop)
    }

    /// Like `copy`, but leaves whatever is already at `to`. Says whether it copied.
    pub fn copy_if_new(&self, from: &Path, to: &Path) -> io::Result<bool> {
        match self.stage_copy(from, to)?.persist_noclobber(to) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Copy a file to a place where nothing is, with its date and whether it can run. Where the drive
    /// can, both share their space until one is changed. Says whether they do.
    pub fn clone_file(&self, from: &Path, to: &Path) -> io::Result<bool> {
        let mut source = self.open(from)?;
        let (folder, name) = self.parent(to)?;
        #[cfg(target_os = "macos")]
        if folder.clone_file(&source, &name).is_ok() {
            return Ok(true);
        }
        let meta = source.metadata()?;
        let mut staged = Staged::new(folder, to.parent().unwrap_or(to), &name)?;
        let shares = share_space(&source, staged.as_file());
        if !shares {
            io::copy(&mut source, staged.as_file_mut())?;
        }
        staged.as_file().set_modified(meta.modified()?)?;
        #[cfg(unix)]
        staged.as_file().set_permissions(meta.permissions())?;
        staged.keep();
        Ok(shares)
    }

    /// Give a folder another name beside its old one. Nothing may have that name.
    pub fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        let (folder, name) = self.parent(from)?;
        let new = to.file_name().filter(|_| from.parent() == to.parent());
        folder.rename_new(&name, new.ok_or_else(|| refused(to, "isn’t beside the folder to rename"))?)
    }

    fn stage_copy(&self, from: &Path, to: &Path) -> io::Result<Staged> {
        let mut source = self.open(from)?;
        let modified = source.metadata()?.modified()?;
        self.stage(to, |staged| {
            io::copy(&mut source, staged)?;
            staged.set_modified(modified)
        })
    }

    /// Write a new file beside `path`, ready to be put in its place.
    pub fn stage(&self, path: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<Staged> {
        let name = format!(".tmp{}", uuid::Uuid::new_v4().simple());
        self.stage_as(&path.with_file_name(name), fill)
    }

    /// Like `stage`, but the new file is `path` itself. Fails if anything has that name.
    pub fn stage_as(&self, path: &Path, fill: impl FnOnce(&mut File) -> io::Result<()>) -> io::Result<Staged> {
        let (folder, name) = self.parent(path)?;
        let mut staged = Staged::new(folder, path.parent().unwrap_or(path), &name)?;
        fill(staged.as_file_mut())?;
        Ok(staged)
    }

    /// Open a file or folder to change what the system notes about it: its date, its permissions
    /// or where it came from. Not a file with a second name, which can be anywhere on the drive.
    pub fn open_to_note(&self, path: &Path) -> io::Result<File> {
        if self.metadata(path)?.is_dir() {
            return Ok(self.folder(path)?.into_file());
        }
        self.open_sole(path, File::options().read(true))
    }

    /// Wait until everything written so far to the drive that `folder` is on is safely there, names of
    /// files included. Only Linux needs this: other systems write changes to folders in order, so
    /// what is deleted later can't be gone while what was made before isn't there yet.
    pub fn sync_drive(&self, folder: &Path) -> io::Result<()> {
        let _open = self.folder(folder)?.into_file();
        #[cfg(target_os = "linux")]
        // SAFETY: the descriptor belongs to `_open`, which is open.
        if unsafe { libc::syncfs(std::os::fd::AsRawFd::as_raw_fd(&_open)) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn open_sole(&self, path: &Path, options: &mut fs::OpenOptions) -> io::Result<File> {
        let file = self.open_as(path, options)?;
        if count_names(&file)? == 1 { Ok(file) } else { Err(refused(path, "has a second name somewhere")) }
    }

    /// Change the date of a normal file.
    pub fn set_modified(&self, path: &Path, date: std::time::SystemTime) -> io::Result<()> {
        // On Windows only a file opened for writing can be given a date.
        self.open_sole(path, File::options().write(true))?.set_modified(date)
    }

    /// Give a file its date for certain. One that can't be changed, because it is read-only or has a
    /// second name, is replaced by a copy.
    pub fn date(&self, path: &Path, date: std::time::SystemTime) -> io::Result<()> {
        if self.metadata(path)?.modified()? == date || self.set_modified(path, date).is_ok() {
            return Ok(());
        }
        let mut source = self.open(path)?;
        let staged = self.stage(path, |staged| {
            io::copy(&mut source, staged)?;
            staged.set_modified(date)
        })?;
        staged.persist(path).map(drop)
    }

    /// Delete a file, or the link in its place. Nothing there is fine.
    pub fn remove_file(&self, path: &Path) -> io::Result<()> {
        self.place(path)?;
        or_nothing(self.remove_known(path))
    }

    /// `remove_file` for one that was just seen there. Finding nothing means that this isn't its name.
    pub fn remove_known(&self, path: &Path) -> io::Result<()> {
        self.parent(path).and_then(|(folder, name)| folder.remove(&name))
    }

    /// Take back the right to read, change and delete everything in `dir`, which a game can give up.
    pub fn regain(&self, dir: &Path) -> io::Result<()> {
        self.folder(dir)?.regain_all()
    }

    /// Delete a folder and all it holds, but nothing its links lead to. Nothing there is fine.
    pub fn remove_dir_all(&self, dir: &Path) -> io::Result<()> {
        or_nothing(self.within(dir).and_then(|(folder, name)| folder.remove_all(&name)))
    }

    /// Delete a folder only if nothing is in it.
    pub fn remove_empty_dir(&self, dir: &Path) -> io::Result<()> {
        self.within(dir).and_then(|(folder, name)| folder.remove_empty(&name))
    }

    /// `parent`, also for the folder where checking starts, which lies in one of the reader's.
    fn within(&self, dir: &Path) -> io::Result<(Folder, OsString)> {
        self.check(dir)?;
        match (self.is_readers_own(dir), dir.parent(), dir.file_name()) {
            (true, Some(parent), Some(name)) => Ok((Folder::open(parent)?, name.into())),
            _ => self.parent(dir),
        }
    }

    /// Let a program in the title run, if it can't already.
    #[cfg(unix)]
    pub fn set_executable(&self, path: &Path) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let file = self.open_sole(path, File::options().read(true))?;
        let mode = file.metadata()?.permissions().mode();
        if mode & 0o111 == 0 {
            file.set_permissions(fs::Permissions::from_mode(mode | 0o755))?;
        }
        Ok(())
    }
}

/// For a path the reader or VNCove chose as a whole, such as a title, an archive to import or the
/// library. A link there is their own and is followed. Never for a path below a title.
pub mod chosen {
    use super::*;

    pub fn exists(path: &Path) -> bool {
        path.exists()
    }

    pub fn is_dir(path: &Path) -> bool {
        path.is_dir()
    }

    pub fn is_file(path: &Path) -> bool {
        path.is_file()
    }

    pub fn real(path: &Path) -> io::Result<PathBuf> {
        path.canonicalize()
    }

    pub fn open(path: &Path) -> io::Result<File> {
        File::open(path)
    }

    pub fn read_to_string(path: &Path) -> io::Result<String> {
        fs::read_to_string(path)
    }

    pub fn create_dir_all(dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)
    }
}

/// The folder a title may read. A title can also be a single program.
pub fn title_folder(game_path: &Path) -> PathBuf {
    match game_path.parent() {
        Some(parent) if game_path.is_file() => parent.to_path_buf(),
        _ => game_path.to_path_buf(),
    }
}

/// Btrfs, XFS and a few others can do this.
#[cfg(target_os = "linux")]
fn share_space(from: &File, to: &File) -> bool {
    use std::os::fd::AsRawFd;
    // SAFETY: both files are open.
    unsafe { libc::ioctl(to.as_raw_fd(), libc::FICLONE as _, from.as_raw_fd()) == 0 }
}

#[cfg(not(target_os = "linux"))]
fn share_space(_from: &File, _to: &File) -> bool {
    false
}

/// On Windows `file:name` is a hidden stream of `file`.
fn is_one_name(name: &OsStr) -> bool {
    !(cfg!(windows) && name.to_string_lossy().contains(':'))
}

/// The steps of `inner`, the part of `path` that a game could have made.
fn plain_names<'a>(path: &Path, inner: &'a Path) -> io::Result<Vec<&'a OsStr>> {
    inner
        .components()
        .map(|part| match part {
            Component::Normal(name) if is_one_name(name) => Ok(name),
            _ => Err(refused(path, "isn’t a plain path")),
        })
        .collect()
}

fn or_nothing(result: io::Result<()>) -> io::Result<()> {
    result.or_else(|e| if e.kind() == io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
}

/// How many names an open file has.
#[cfg(unix)]
fn count_names(file: &File) -> io::Result<u64> {
    Ok(std::os::unix::fs::MetadataExt::nlink(&file.metadata()?))
}

#[cfg(windows)]
fn count_names(file: &File) -> io::Result<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the handle is open.
    match unsafe { GetFileInformationByHandle(file.as_raw_handle().cast(), &mut info) } {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(info.nNumberOfLinks.into()),
    }
}

/// Where an open file really is.
#[cfg(target_os = "macos")]
fn real_path(file: &File) -> io::Result<PathBuf> {
    use std::os::{fd::AsRawFd, unix::ffi::OsStrExt};
    let mut buffer = [0u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes at most PATH_MAX bytes, NUL included.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) } == -1 {
        return Err(io::Error::last_os_error());
    }
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    Ok(PathBuf::from(OsStr::from_bytes(&buffer[..end])))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn real_path(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(windows)]
fn real_path(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut buffer = vec![0u16; 1024];
    loop {
        // SAFETY: the handle is open and the buffer is as long as stated.
        let length = unsafe {
            GetFinalPathNameByHandleW(file.as_raw_handle().cast(), buffer.as_mut_ptr(), buffer.len() as u32, 0)
        } as usize;
        match length {
            0 => return Err(io::Error::last_os_error()),
            _ if length > buffer.len() => buffer.resize(length, 0),
            _ => return Ok(std::ffi::OsString::from_wide(&buffer[..length]).into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link_tests::link::link_dir;

    /// `Title/deep/save` beside `outside/save`.
    fn title() -> (tempfile::TempDir, PathBuf, PathBuf, GameFiles) {
        let temp = tempfile::tempdir().unwrap();
        let (title, outside) = (temp.path().join("Title"), temp.path().join("outside"));
        for dir in [&title.join("deep"), &outside] {
            fs::create_dir_all(dir).unwrap();
            fs::write(dir.join("save"), dir.file_name().unwrap().to_str().unwrap()).unwrap();
        }
        let files = GameFiles::title(&title);
        (temp, title, outside, files)
    }

    #[test]
    fn a_title_s_own_files_can_be_used() {
        let (_temp, title, _, files) = title();
        let save = title.join("deep/save");
        assert_eq!(files.read_to_string(&save).unwrap(), "deep");
        assert_eq!(files.read_to_string(&title.canonicalize().unwrap().join("deep/save")).unwrap(), "deep");
        files.create_dir_all(&title.join("a/b")).unwrap();
        files.copy(&save, &title.join("a/b/copy")).unwrap();
        assert!(!files.copy_if_new(&save, &title.join("a/b/copy")).unwrap());
        files.write(&save, b"new").unwrap();
        assert_eq!(files.size(&title), 3 + 4);
        files.remove_file(&save).unwrap();
        files.remove_file(&save).expect("nothing there is fine");
        assert!(!files.exists(&save));
        files.remove_dir_all(&title.join("a")).unwrap();
        assert!(!files.is_dir(&title.join("a")));
    }

    /// Each of these links is a longer way than the last one, and the way never ends.
    #[test]
    #[cfg(unix)]
    fn a_link_that_never_ends_is_given_up() {
        let (_temp, title, _, files) = title();
        let link = title.join("round");
        std::os::unix::fs::symlink("round/".repeat(100), &link).unwrap();
        let mut steps = 1000;
        let refused = files.leads_to(&title, &link, &mut steps).unwrap_err();
        assert_eq!((refused.kind(), steps), (io::ErrorKind::PermissionDenied, 0));
        // Nothing is left for another one.
        std::os::unix::fs::symlink("deep", title.join("short")).unwrap();
        assert!(files.leads_to(&title, &title.join("short"), &mut steps).is_err());
        assert_eq!(files.leads_to(&title, &title.join("short"), &mut 2).unwrap(), title.join("deep"));
    }

    #[test]
    fn a_title_folder_that_is_the_reader_s_link_can_be_used() {
        let (temp, title, ..) = title();
        let shelf = temp.path().join("shelf");
        link_dir(&title, &shelf).unwrap();
        let files = GameFiles::title(&shelf);
        assert!(files.is_dir(&shelf));
        assert_eq!(files.size(&shelf), 4);
        assert_eq!(files.real(&shelf.join("deep")).unwrap(), title.canonicalize().unwrap().join("deep"));
    }

    #[test]
    fn a_link_is_refused_at_every_level_and_for_everything() {
        for (link, inner) in [("link", "save"), ("deep/link", "save"), ("link", "further/save")] {
            let (_temp, title, outside, files) = title();
            fs::create_dir_all(outside.join("further")).unwrap();
            fs::write(outside.join("further/save"), "outside").unwrap();
            let link = title.join(link);
            link_dir(&outside, &link).unwrap();
            let path = link.join(inner);
            let own = title.join("deep/save");
            assert!(files.check(&path).is_err() && files.check(&link).is_err());
            assert!(!files.exists(&path) && !files.is_dir(&link) && !files.is_file(&path));
            assert!(files.open(&path).is_err() && files.list(&link).is_err() && files.walk(&link).is_err());
            assert!(files.write(&path, b"x").is_err() && files.remove_file(&path).is_err());
            assert!(files.copy(&path, &own).is_err() && files.copy(&own, &path).is_err());
            assert!(files.create_dir_all(&link.join("new")).is_err() && files.remove_dir_all(&link).is_err());
            assert_eq!(fs::read_to_string(outside.join(inner)).unwrap(), "outside");
            assert!(!outside.join("new").exists());
            assert_eq!(files.files(&title).count(), 1);
            files.remove_dir_all(&title).unwrap();
            assert!(outside.join("save").exists());
        }
    }

    #[test]
    fn a_link_that_leads_nowhere_yet_is_refused() {
        let (temp, title, _, files) = title();
        let later = temp.path().join("later");
        link_dir(&later, &title.join("link")).unwrap();
        assert!(files.check(&title.join("link")).is_err());
        assert!(files.create_dir_all(&title.join("link/saves")).is_err());
        assert!(files.write(&title.join("link/save"), b"x").is_err());
        assert!(!later.exists());
    }

    #[test]
    fn nothing_outside_the_title_is_reached_by_name() {
        let (_temp, title, outside, files) = title();
        for path in [outside.join("save"), title.join("../outside/save"), title.join("deep/../../outside/save")] {
            assert!(files.read(&path).is_err() && files.write(&path, b"x").is_err() && files.remove_file(&path).is_err());
        }
        assert_eq!(fs::read_to_string(outside.join("save")).unwrap(), "outside");
    }

    /// The reader may keep games on another disk behind a link of their own.
    #[test]
    fn a_link_above_the_title_is_the_reader_s_own() {
        let (temp, title, _, _) = title();
        link_dir(temp.path(), &title.join("../library")).unwrap();
        let through = temp.path().join("library/Title");
        assert_eq!(GameFiles::title(&through).read_to_string(&through.join("deep/save")).unwrap(), "deep");
    }

    /// The name of a sandbox is VNCove's, so nobody has a reason to make it a link.
    #[test]
    fn a_sandbox_that_is_a_link_is_refused() {
        let (temp, _, outside, _) = title();
        let files = GameFiles::sandbox(temp.path(), "title");
        fs::create_dir_all(temp.path().join("sandboxes")).unwrap();
        link_dir(&outside, &temp.path().join("sandboxes/title")).unwrap();
        assert!(files.read(&temp.path().join("sandboxes/title/save")).is_err());
        assert!(files.remove_dir_all(&temp.path().join("sandboxes/title")).is_err());
        assert!(files.check(&temp.path().join("sandboxes/other/save")).is_err());
        assert!(outside.join("save").exists());
    }

    /// What `open` relies on when a running game swaps a folder after the check.
    #[test]
    fn where_an_opened_file_really_is_decides() {
        let (_temp, title, outside, files) = title();
        let opened = File::open(outside.join("save")).unwrap();
        assert!(files.confirm(&title.join("deep/save"), &opened).is_err());
        assert!(files.confirm(&title.join("deep/save"), &File::open(title.join("deep/save")).unwrap()).is_ok());
    }

    #[test]
    #[cfg(unix)]
    fn a_linked_file_is_not_read_run_or_followed() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let (_temp, title, outside, files) = title();
        let (link, private) = (title.join("link"), outside.join("save"));
        let mode = || fs::metadata(&private).unwrap().permissions().mode();
        symlink(&private, &link).unwrap();
        let before = mode();
        assert!(files.read(&link).is_err() && files.copy(&link, &title.join("copy")).is_err());
        assert!(files.set_executable(&link).is_err());
        assert_eq!(mode(), before);
        files.write(&link, b"mine").unwrap();
        assert_eq!(fs::read_to_string(&private).unwrap(), "outside");
        assert_eq!(files.read(&link).unwrap(), b"mine");
        symlink(&private, title.join("again")).unwrap();
        files.remove_file(&title.join("again")).unwrap();
        assert!(private.exists());
        assert!(fs::symlink_metadata(title.join("again")).is_err());
    }

    /// What a running game could do between a check and the act: here the folder is swapped for a
    /// link after VNCove has opened it.
    #[test]
    #[cfg(unix)]
    fn a_folder_swapped_for_a_link_while_in_use_changes_nothing_outside() {
        let (_temp, title, outside, files) = title();
        let swap = || {
            let _ = fs::remove_file(title.join("deep"));
            fs::rename(title.join("deep"), title.join("moved")).unwrap();
            link_dir(&outside, &title.join("deep")).unwrap();
        };
        let undo = || {
            fs::remove_file(title.join("deep")).unwrap();
            fs::rename(title.join("moved"), title.join("deep")).unwrap();
        };
        fs::create_dir(outside.join("empty")).unwrap();
        fs::create_dir(title.join("deep/empty")).unwrap();
        let outside_is_as_before = || {
            let mut names: Vec<_> = fs::read_dir(&outside).unwrap().flatten().map(|e| e.file_name()).collect();
            names.sort();
            assert_eq!(names, ["empty", "save"]);
            assert_eq!(fs::read_to_string(outside.join("save")).unwrap(), "outside");
        };

        let folder = files.folder(&title.join("deep")).unwrap();
        swap();
        folder.make("new".as_ref()).unwrap();
        folder.new_file("file".as_ref()).unwrap();
        folder.remove("save".as_ref()).unwrap();
        folder.remove_empty("empty".as_ref()).unwrap();
        outside_is_as_before();
        assert!(title.join("moved/new").is_dir() && title.join("moved/file").is_file());
        undo();

        // A staged file goes into the folder it was made in, whether it is kept or dropped.
        for keep in [true, false] {
            fs::write(title.join("deep/save"), "deep").unwrap();
            let name = title.join("deep/save");
            let staged = files.stage(&name, |file| file.write_all(b"staged")).unwrap();
            swap();
            if keep { drop(staged.persist(&name).unwrap()) } else { drop(staged) }
            outside_is_as_before();
            assert_eq!(fs::read_to_string(title.join("moved/save")).unwrap(), if keep { "staged" } else { "deep" });
            undo();
        }
        let staged = files.stage_as(&title.join("deep/half"), |_| Ok(())).unwrap();
        fs::write(outside.join("half"), "theirs").unwrap();
        swap();
        drop(staged);
        assert_eq!(fs::read_to_string(outside.join("half")).unwrap(), "theirs");
    }

    /// The same on Windows, where a folder that VNCove has open can't be swapped at all.
    #[test]
    #[cfg(windows)]
    fn a_folder_in_use_can_not_be_swapped() {
        let (_temp, title, _, files) = title();
        fs::create_dir(title.join("deep/inner")).unwrap();
        let held = files.folder(&title.join("deep/inner")).unwrap();
        assert!(fs::rename(title.join("deep/inner"), title.join("deep/moved")).is_err());
        assert!(fs::rename(title.join("deep"), title.join("moved")).is_err());
        drop(held);
        let staged = files.stage(&title.join("deep/new"), |_| Ok(())).unwrap();
        assert!(fs::rename(title.join("deep"), title.join("moved")).is_err());
        drop(staged);
        fs::rename(title.join("deep"), title.join("moved")).unwrap();
    }

    #[test]
    fn a_staged_file_replaces_or_keeps_what_is_there() {
        let (_temp, title, _, files) = title();
        let save = title.join("deep/save");
        let count = || fs::read_dir(title.join("deep")).unwrap().count();
        let stage = |text: &'static str| files.stage(&save, |file| file.write_all(text.as_bytes())).unwrap();
        let kept = stage("second").persist_noclobber(&save).unwrap_err();
        assert_eq!(kept.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!((fs::read_to_string(&save).unwrap().as_str(), count()), ("deep", 1));
        stage("third").persist(&save).unwrap();
        assert_eq!((fs::read_to_string(&save).unwrap().as_str(), count()), ("third", 1));
        let new = title.join("deep/new");
        files.stage(&new, |_| Ok(())).unwrap().persist_noclobber(&new).unwrap();
        assert!(stage("fourth").persist(&title.join("elsewhere")).is_err());
        assert_eq!(count(), 2);
    }

    /// A second name for a file can be anywhere on the same drive, so what is changed in place
    /// would change there too.
    #[test]
    fn a_file_with_a_second_name_is_not_changed_in_place() {
        let (_temp, title, outside, files) = title();
        let (private, own) = (outside.join("save"), title.join("deep/second"));
        fs::hard_link(&private, &own).unwrap();
        let before = fs::metadata(&private).unwrap();
        assert!(files.set_modified(&own, std::time::UNIX_EPOCH).is_err());
        #[cfg(unix)]
        assert!(files.set_executable(&own).is_err());
        let after = fs::metadata(&private).unwrap();
        assert_eq!(after.modified().unwrap(), before.modified().unwrap());
        assert_eq!(after.permissions(), before.permissions());
        files.write(&own, b"mine").unwrap();
        assert_eq!(fs::read_to_string(&private).unwrap(), "outside");
        files.set_modified(&own, std::time::UNIX_EPOCH).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_pipe_is_not_waited_for() {
        let (_temp, title, _, files) = title();
        let pipe = std::ffi::CString::new(title.join("pipe").to_str().unwrap()).unwrap();
        // SAFETY: the path ends in NUL.
        assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
        assert!(files.open(&title.join("pipe")).is_err());
    }
}
