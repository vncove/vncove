//! Lists a title's files with their contents, before every launch.
//!
//! Every file is read every time. A game can write to some of the files listed here, and no size,
//! date or other mark that the system keeps about a file proves that its contents are the same: a
//! program can set most of them, and a write through memory may change none.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::game_files::GameFiles;

/// The SHA-256 of each file in a folder, by the file's name from [`name_of`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Files(pub BTreeMap<String, String>);

impl Files {
    /// Names exactly these contents.
    pub fn token(&self) -> String {
        let mut hash = Sha256::new();
        for (name, contents) in &self.0 {
            // Lengths first, so no two lists can read the same.
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name);
            hash.update(contents);
        }
        hex(hash)
    }

    /// List `folder`, one of `title`'s, without what `skip` says to leave out. It is given a file's
    /// path, its name in the list and whether the system would run it.
    pub fn list(title: &GameFiles, folder: &Path, skip: impl Fn(&Path, &str, bool) -> bool) -> Result<Files, String> {
        let found = walk(title, folder, skip).map_err(|e| format!("VNCove couldn’t check this title’s files. {e}"))?;
        let next = AtomicUsize::new(0);
        let done = Mutex::new(BTreeMap::new());
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(2, |n| n.get().clamp(1, 4)) {
                scope.spawn(|| {
                    while let Some((name, path)) = found.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let hash = hash_file(title, path);
                        if let Ok(mut done) = done.lock() {
                            done.insert(name.clone(), hash);
                        }
                    }
                });
            }
        });
        let done = done.into_inner().map_err(|e| e.to_string())?;
        if done.len() != found.len() {
            return Err("VNCove couldn’t check all of this title’s files.".into());
        }
        let read = |(name, hash): (String, std::io::Result<String>)| match hash {
            Ok(hash) => Ok((name, hash)),
            Err(e) => Err(format!("VNCove couldn’t read “{}” to check it. {e}", super::plain_name(&path_of(&name).to_string_lossy()))),
        };
        done.into_iter().map(read).collect::<Result<_, _>>().map(Files)
    }
}

pub fn hex(hash: Sha256) -> String {
    hex_of(&hash.finalize())
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A file's way from the listed folder as text, with `/` between the steps. One that isn't text,
/// which every system but macOS allows, becomes `/` and its bytes in hex. No other way starts with
/// `/`, so two files never share a name, and `path_of` always finds the same file again.
pub fn name_of(way: &Path) -> String {
    match way.to_str() {
        Some(name) if cfg!(windows) => name.replace('\\', "/"),
        Some(name) => name.to_owned(),
        None => format!("/{}", hex_of(&bytes_of(way.as_os_str()))),
    }
}

/// The way that a name from `name_of` stands for.
pub fn path_of(name: &str) -> PathBuf {
    let Some(hex) = name.strip_prefix('/') else { return name.into() };
    let bytes: Option<Vec<u8>> =
        hex.as_bytes().chunks(2).map(|two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()).collect();
    // Anything else stays a path from `/` on, which nothing accepts for a file of the title.
    bytes.map_or_else(|| name.into(), |bytes| os_string(bytes).into())
}

#[cfg(unix)]
fn bytes_of(name: &OsStr) -> Vec<u8> {
    std::os::unix::ffi::OsStrExt::as_bytes(name).to_vec()
}

#[cfg(unix)]
fn os_string(bytes: Vec<u8>) -> OsString {
    std::os::unix::ffi::OsStringExt::from_vec(bytes)
}

#[cfg(windows)]
fn bytes_of(name: &OsStr) -> Vec<u8> {
    std::os::windows::ffi::OsStrExt::encode_wide(name).flat_map(u16::to_le_bytes).collect()
}

#[cfg(windows)]
fn os_string(bytes: Vec<u8>) -> OsString {
    let wide: Vec<u16> = bytes.as_chunks().0.iter().copied().map(u16::from_le_bytes).collect();
    std::os::windows::ffi::OsStringExt::from_wide(&wide)
}

fn walk(title: &GameFiles, folder: &Path, skip: impl Fn(&Path, &str, bool) -> bool) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut found = Vec::new();
    for entry in title.walk(folder)?.min_depth(1) {
        let entry = entry?;
        let path = entry.path();
        let meta = metadata_of_entry(path)?;
        if meta.is_dir() {
            continue;
        }
        let name = name_of(path.strip_prefix(folder).map_err(std::io::Error::other)?);
        if meta.is_file() && skip(path, &name, is_program(path, &meta)) {
            continue;
        }
        found.push((name, path.to_owned()));
    }
    Ok(found)
}

/// Whether the system would run this file as a program, whatever its name.
#[cfg(unix)]
pub fn is_program(path: &Path, meta: &fs::Metadata) -> bool {
    std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0 && !marks_every_file(path)
}

#[cfg(not(unix))]
pub fn is_program(_path: &Path, _meta: &fs::Metadata) -> bool {
    false
}

/// Drives made for Windows can't record which files are programs, so they show every file as one.
#[cfg(unix)]
fn marks_every_file(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    // SAFETY: the path ends in NUL, and an all-zero `statfs` is valid.
    let drive = unsafe {
        let mut drive: libc::statfs = std::mem::zeroed();
        if libc::statfs(path.as_ptr(), &mut drive) != 0 {
            return false;
        }
        drive
    };
    #[cfg(target_os = "macos")]
    {
        // SAFETY: the system ends the name with NUL.
        let kind = unsafe { std::ffi::CStr::from_ptr(drive.f_fstypename.as_ptr()) };
        matches!(kind.to_bytes(), b"exfat" | b"msdos" | b"ntfs")
    }
    #[cfg(not(target_os = "macos"))]
    {
        const EXFAT: u32 = 0x2011_BAB0;
        const FAT: u32 = 0x4D44;
        const NTFS: u32 = 0x7366_746E;
        const FUSE_ON_A_DRIVE: u32 = 0x6573_5546;
        matches!(drive.f_type as u32, EXFAT | FAT | NTFS | FUSE_ON_A_DRIVE)
    }
}

#[allow(clippy::disallowed_methods, reason = "looks at a link itself, and never at what it leads to")]
fn metadata_of_entry(path: &Path) -> std::io::Result<fs::Metadata> {
    fs::symlink_metadata(path)
}

/// The hash of a normal file's contents. Something else is told apart from every normal file: a link
/// by where it leads, and the rest, such as a pipe, by being none.
#[allow(clippy::disallowed_methods, reason = "looks at a link itself, and never at what it leads to")]
fn hash_file(title: &GameFiles, path: &Path) -> std::io::Result<String> {
    let kind = metadata_of_entry(path)?.file_type();
    if kind.is_symlink() {
        return Ok(format!("link:{}", hex_of(&bytes_of(fs::read_link(path)?.as_os_str()))));
    }
    if !kind.is_file() {
        return Ok("neither a file nor a link".into());
    }
    let mut hash = Sha256::new();
    let mut file = title.open(path)?;
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hex(hash)),
            read => hash.update(&buffer[..read]),
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "makes and checks its own files")]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_is_text_stays_as_it_is() {
        for name in ["game/script.rpy", "a note for you.txt", "セーブ/存档.save", "\"game"] {
            assert_eq!((name_of(Path::new(name)).as_str(), path_of(name)), (name, name.into()));
        }
    }

    #[test]
    #[cfg(any(target_os = "linux", windows))]
    fn no_two_files_share_a_name_and_each_name_leads_back() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let odd = [b"\xffevil.rpy".to_vec(), b"\xfeevil.rpy".to_vec()].map(os_string);
        #[cfg(windows)]
        let odd = [0xD800_u16, 0xD801].map(|unit| {
            let mut name: OsString = std::os::windows::ffi::OsStringExt::from_wide(&[unit]);
            name.push("evil.rpy");
            name
        });
        for name in &odd {
            fs::write(dir.path().join(name), "evil").unwrap();
            // What the first one looks like when it is written out.
            fs::write(dir.path().join(format!("{name:?}").replace(['"', '\\', '{', '}'], "_")), "harmless").unwrap();
        }
        let files = Files::list(&GameFiles::title(dir.path()), dir.path(), |_, _, _| false).unwrap();
        assert_eq!(files.0.len(), 4);
        for (name, hash) in &files.0 {
            assert_eq!(*hash, hex(Sha256::new_with_prefix(fs::read(dir.path().join(path_of(name))).unwrap())));
        }
    }

    /// `VNCOVE_LARGE_GAME=<folder> cargo test --release --lib every_file -- --ignored --nocapture`
    #[test]
    #[ignore = "measures how long a large game takes"]
    fn reading_every_file_takes_this_long() {
        let folder = PathBuf::from(std::env::var("VNCOVE_LARGE_GAME").expect("VNCOVE_LARGE_GAME"));
        let title = GameFiles::title(&folder);
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let files = Files::list(&title, &folder, |_, _, _| false).unwrap();
            println!("{} files, {} MB: {:?}", files.0.len(), title.size(&folder) / 1_000_000, start.elapsed());
        }
    }
}
