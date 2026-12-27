//! An open folder of a title, and files on their way into one.
//!
//! A game that is running can rename a folder and put a link in its place between any two steps
//! of VNCove's. What is done through [`Folder`] still happens in the folder that was opened: on
//! Unix because it works from the open folder and not from its path, on Windows because an open
//! folder, and every one above it, can't be renamed or deleted.
#![allow(clippy::disallowed_methods, reason = "this is where the direct calls belong")]

use std::ffi::{OsStr, OsString};
#[cfg(windows)]
use std::fs;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

use super::refused;

/// Every change to a title's files is one step here, so that a test can stop after any of them.
pub mod cut_short {
    #[cfg(test)]
    thread_local!(static LEFT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) });

    /// Do `work` as a VNCove that is killed after so many steps in this thread: from then on, nothing
    /// changes any more. Says whether that happened.
    #[cfg(test)]
    pub fn after(steps: usize, work: impl FnOnce()) -> bool {
        LEFT.set(Some(steps));
        work();
        LEFT.replace(None) == Some(0)
    }

    pub(super) fn step() -> std::io::Result<()> {
        #[cfg(test)]
        match LEFT.get() {
            Some(0) => return Err(std::io::Error::other("cut short")),
            left => LEFT.set(left.map(|left| left - 1)),
        }
        Ok(())
    }
}

pub(super) struct Folder {
    open: File,
    path: PathBuf,
}

impl Folder {
    /// Open the folder where checking starts. A link there is the reader's own.
    pub fn open(path: &Path) -> io::Result<Self> {
        Ok(Self { open: open_folder(path, true)?, path: path.to_path_buf() })
    }

    pub fn into_file(self) -> File {
        self.open
    }

    /// Open a folder in this one, unless it is a link.
    pub fn enter(&self, name: &OsStr) -> io::Result<Self> {
        let path = self.path.join(name);
        #[cfg(unix)]
        let open = self.open_at(name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        #[cfg(windows)]
        let open = open_folder(&path, false)?;
        if open.metadata()?.is_dir() { Ok(Self { open, path }) } else { Err(refused(&path, "isn’t a normal folder")) }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::ffi::{CStr, CString};
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, RawFd};
    use std::os::unix::ffi::OsStrExt;

    fn c(name: &OsStr) -> io::Result<CString> {
        Ok(CString::new(name.as_bytes())?)
    }

    fn done(result: libc::c_int) -> io::Result<()> {
        if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    // SAFETY of the calls below: the folder is open and every name ends in NUL.
    impl Folder {
        fn fd(&self) -> RawFd {
            self.open.as_raw_fd()
        }

        pub(super) fn open_at(&self, name: &OsStr, flags: libc::c_int) -> io::Result<File> {
            let flags = flags | libc::O_NOFOLLOW | libc::O_CLOEXEC;
            match unsafe { libc::openat(self.fd(), c(name)?.as_ptr(), flags, 0o644 as libc::c_uint) } {
                -1 => Err(io::Error::last_os_error()),
                fd => Ok(unsafe { File::from_raw_fd(fd) }),
            }
        }

        pub fn make(&self, name: &OsStr) -> io::Result<()> {
            cut_short::step()?;
            done(unsafe { libc::mkdirat(self.fd(), c(name)?.as_ptr(), 0o777) })
        }

        /// Make a file and open it. Fails if anything has that name.
        pub fn new_file(&self, name: &OsStr) -> io::Result<File> {
            cut_short::step()?;
            self.open_at(name, libc::O_RDWR | libc::O_CREAT | libc::O_EXCL)
        }

        /// Make a file that shares its space with `source`, if the drive can. Fails if anything has
        /// that name.
        #[cfg(target_os = "macos")]
        pub fn clone_file(&self, source: &File, name: &OsStr) -> io::Result<()> {
            cut_short::step()?;
            done(unsafe { libc::fclonefileat(source.as_raw_fd(), self.fd(), c(name)?.as_ptr(), 0) })
        }

        /// Delete a file, or the link in its place.
        pub fn remove(&self, name: &OsStr) -> io::Result<()> {
            cut_short::step()?;
            done(unsafe { libc::unlinkat(self.fd(), c(name)?.as_ptr(), 0) })
        }

        pub fn remove_empty(&self, name: &OsStr) -> io::Result<()> {
            cut_short::step()?;
            done(unsafe { libc::unlinkat(self.fd(), c(name)?.as_ptr(), libc::AT_REMOVEDIR) })
        }

        /// Delete a folder and all it holds, but nothing its links lead to.
        pub fn remove_all(&self, name: &OsStr) -> io::Result<()> {
            let folder = self.enter(name)?;
            for (name, _) in folder.names()? {
                // The system refuses this for a folder, whatever the name was a moment ago.
                match folder.remove(&name) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                    Err(_) => folder.remove_all(&name)?,
                    Ok(()) => {}
                }
            }
            self.remove_empty(name)
        }

        /// Make sure that VNCove may read, change and delete everything in this folder. Links are left
        /// alone, and what they lead to.
        pub fn regain_all(&self) -> io::Result<()> {
            for (name, is_link) in self.names()? {
                if is_link {
                    continue;
                }
                #[cfg(target_os = "macos")]
                regain_from_macos(&self.path.join(&name))?;
                let path = c(&name)?;
                // SAFETY: an all-zero `stat` is valid.
                let mut meta: libc::stat = unsafe { std::mem::zeroed() };
                done(unsafe { libc::fstatat(self.fd(), path.as_ptr(), &mut meta, libc::AT_SYMLINK_NOFOLLOW) })?;
                let is_dir = meta.st_mode & libc::S_IFMT == libc::S_IFDIR;
                let own = match meta.st_mode & libc::S_IFMT {
                    libc::S_IFDIR => 0o700,
                    libc::S_IFREG => 0o600,
                    _ => continue,
                };
                if meta.st_mode & own != own {
                    let mode = meta.st_mode & 0o7777 | own;
                    done(unsafe { libc::fchmodat(self.fd(), path.as_ptr(), mode, libc::AT_SYMLINK_NOFOLLOW) })?;
                }
                if is_dir {
                    self.enter(&name)?.regain_all()?;
                }
            }
            Ok(())
        }

        /// What is in this folder, and whether the system says that it is a link.
        fn names(&self) -> io::Result<Vec<(OsString, bool)>> {
            let own = self.open_at(OsStr::new("."), libc::O_RDONLY | libc::O_DIRECTORY)?;
            let mut names = Vec::new();
            unsafe {
                // Closes the file it is given.
                let list = libc::fdopendir(own.into_raw_fd());
                if list.is_null() {
                    return Err(io::Error::last_os_error());
                }
                while let Some(entry) = libc::readdir(list).as_ref() {
                    let name = OsStr::from_bytes(CStr::from_ptr(entry.d_name.as_ptr()).to_bytes());
                    if name != "." && name != ".." {
                        names.push((name.to_owned(), entry.d_type == libc::DT_LNK));
                    }
                }
                libc::closedir(list);
            }
            Ok(names)
        }

        /// Give a file its final name, in place of whatever has it.
        pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
            cut_short::step()?;
            done(unsafe { libc::renameat(self.fd(), c(from)?.as_ptr(), self.fd(), c(to)?.as_ptr()) })
        }

        /// `rename`, but only if nothing has that name.
        pub fn rename_new(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
            cut_short::step()?;
            let (old, new, fd) = (c(from)?, c(to)?, self.fd());
            #[cfg(target_os = "macos")]
            let result = unsafe { libc::renameatx_np(fd, old.as_ptr(), fd, new.as_ptr(), libc::RENAME_EXCL) };
            #[cfg(target_os = "linux")]
            let result = unsafe {
                libc::syscall(libc::SYS_renameat2, fd, old.as_ptr(), fd, new.as_ptr(), libc::RENAME_NOREPLACE)
            } as libc::c_int;
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            let result = -1;
            match done(result) {
                // Some drives can't do it in one step.
                Err(e) if !matches!(e.raw_os_error(), Some(libc::EINVAL | libc::ENOTSUP | libc::ENOSYS)) => Err(e),
                Ok(()) => Ok(()),
                Err(_) => {
                    let taken = unsafe { libc::faccessat(fd, new.as_ptr(), libc::F_OK, libc::AT_SYMLINK_NOFOLLOW) } == 0;
                    if taken { Err(io::ErrorKind::AlreadyExists.into()) } else { self.rename(from, to) }
                }
            }
        }
    }
}

/// Lift a lock from a file, or a list of who may use it, both of which count before its mode. Not for
/// a link, which this would follow.
#[cfg(target_os = "macos")]
fn regain_from_macos(path: &Path) -> io::Result<()> {
    use std::ffi::c_void;
    extern "C" {
        fn acl_init(count: libc::c_int) -> *mut c_void;
        fn acl_free(acl: *mut c_void) -> libc::c_int;
        fn acl_get_file(path: *const libc::c_char, kind: libc::c_int) -> *mut c_void;
        fn acl_set_file(path: *const libc::c_char, kind: libc::c_int, acl: *mut c_void) -> libc::c_int;
    }
    const ACL_TYPE_EXTENDED: libc::c_int = 0x100;
    let path = std::ffi::CString::new(std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str()))?;
    let done = |result: libc::c_int| if result == 0 { Ok(()) } else { Err(io::Error::last_os_error()) };
    // SAFETY: the path ends in NUL, and each list is freed once.
    unsafe {
        let acl = acl_get_file(path.as_ptr(), ACL_TYPE_EXTENDED);
        // The list itself may forbid reading it.
        if !acl.is_null() || io::Error::last_os_error().kind() != io::ErrorKind::NotFound {
            if !acl.is_null() {
                acl_free(acl);
            }
            let clear = || {
                let none = acl_init(0);
                let result = done(acl_set_file(path.as_ptr(), ACL_TYPE_EXTENDED, none));
                acl_free(none);
                result
            };
            // A lock counts before the list, and may be impossible to see because of it.
            clear().or_else(|_| done(libc::chflags(path.as_ptr(), 0)).and_then(|()| clear()))?;
        }
        let mut meta: libc::stat = std::mem::zeroed();
        done(libc::stat(path.as_ptr(), &mut meta))?;
        let locked = libc::UF_IMMUTABLE | libc::UF_APPEND;
        if meta.st_flags & locked != 0 {
            done(libc::chflags(path.as_ptr(), meta.st_flags & !locked))?;
        }
    }
    Ok(())
}

#[cfg(windows)]
impl Folder {
    /// Make sure that VNCove may change and delete everything in this folder. Links are left alone, and
    /// what they lead to.
    #[allow(clippy::permissions_set_readonly_false, reason = "on Windows this is only an attribute")]
    pub fn regain_all(&self) -> io::Result<()> {
        for entry in walkdir::WalkDir::new(&self.path).min_depth(1) {
            let entry = entry?;
            let mut rights = fs::symlink_metadata(entry.path())?.permissions();
            if rights.readonly() && !entry.path_is_symlink() {
                rights.set_readonly(false);
                fs::set_permissions(entry.path(), rights)?;
            }
        }
        Ok(())
    }

    pub fn make(&self, name: &OsStr) -> io::Result<()> {
        cut_short::step()?;
        fs::create_dir(self.path.join(name))
    }

    /// Make a file and open it. Fails if anything has that name.
    pub fn new_file(&self, name: &OsStr) -> io::Result<File> {
        cut_short::step()?;
        File::options().read(true).write(true).create_new(true).open(self.path.join(name))
    }

    /// Delete a file, or the link in its place.
    pub fn remove(&self, name: &OsStr) -> io::Result<()> {
        cut_short::step()?;
        fs::remove_file(self.path.join(name))
    }

    pub fn remove_empty(&self, name: &OsStr) -> io::Result<()> {
        cut_short::step()?;
        fs::remove_dir(self.path.join(name))
    }

    /// Delete a folder and all it holds, but nothing its links lead to.
    pub fn remove_all(&self, name: &OsStr) -> io::Result<()> {
        cut_short::step()?;
        fs::remove_dir_all(self.path.join(name))
    }

    /// Give a file its final name, in place of whatever has it.
    pub fn rename(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        cut_short::step()?;
        fs::rename(self.path.join(from), self.path.join(to))
    }

    /// `rename`, but only if nothing has that name.
    pub fn rename_new(&self, from: &OsStr, to: &OsStr) -> io::Result<()> {
        cut_short::step()?;
        use std::os::windows::ffi::OsStrExt;
        let [from, to] = [from, to].map(|name| -> Vec<u16> {
            std::path::absolute(self.path.join(name)).unwrap_or_default().as_os_str().encode_wide().chain([0]).collect()
        });
        // SAFETY: both paths end in NUL.
        match unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } {
            0 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        }
    }
}

fn open_folder(path: &Path, follow: bool) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_DIRECTORY | if follow { 0 } else { libc::O_NOFOLLOW },
    );
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem as api;
        let own = if follow { 0 } else { api::FILE_FLAG_OPEN_REPARSE_POINT };
        // Not shared for deleting, which includes renaming.
        options.custom_flags(api::FILE_FLAG_BACKUP_SEMANTICS | own).share_mode(api::FILE_SHARE_READ | api::FILE_SHARE_WRITE);
    }
    options.open(path)
}

/// A new file beside the place it is meant for. Deleted unless it is put there.
pub struct Staged {
    folder: Folder,
    /// The folder as the caller names it.
    dir: PathBuf,
    name: OsString,
    file: File,
    placed: bool,
}

impl Staged {
    pub(super) fn new(folder: Folder, dir: &Path, name: &OsStr) -> io::Result<Self> {
        let file = folder.new_file(name)?;
        Ok(Self { folder, dir: dir.to_path_buf(), name: name.to_owned(), file, placed: false })
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(&self.name)
    }

    pub fn as_file(&self) -> &File {
        &self.file
    }

    pub(super) fn as_file_mut(&mut self) -> &mut File {
        &mut self.file
    }

    /// Leave the file where it is.
    pub(super) fn keep(mut self) {
        self.placed = true;
    }

    /// Put the file at `path`, in the same folder, in place of whatever is there.
    pub fn persist(self, path: &Path) -> io::Result<File> {
        self.place(path, Folder::rename)
    }

    /// `persist`, but fails with `AlreadyExists` if something is there.
    pub fn persist_noclobber(self, path: &Path) -> io::Result<File> {
        self.place(path, Folder::rename_new)
    }

    fn place(mut self, path: &Path, rename: fn(&Folder, &OsStr, &OsStr) -> io::Result<()>) -> io::Result<File> {
        let name = path.file_name().filter(|_| path.parent() == Some(&self.dir));
        rename(&self.folder, &self.name, name.ok_or_else(|| refused(path, "isn’t where this file was made"))?)?;
        self.placed = true;
        self.file.try_clone()
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.placed {
            let _ = self.folder.remove(&self.name);
        }
    }
}
