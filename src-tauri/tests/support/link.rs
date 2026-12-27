//! Makes a folder that is really a link to another one, the way a game could: a symbolic link, or
//! on Windows a junction, which needs no special rights. Used by the tests and the hostile game.

use std::io;
use std::path::Path;

#[cfg(unix)]
pub fn link_dir(to: &Path, link: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, link)
}

/// Asks the file system directly. `mklink` is a command of `cmd`, so it can also fail for reasons
/// that have nothing to do with links.
#[cfg(windows)]
pub fn link_dir(to: &Path, link: &Path) -> io::Result<()> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};
    use windows_sys::Win32::System::{Ioctl::FSCTL_SET_REPARSE_POINT, IO::DeviceIoControl};
    const MOUNT_POINT: u32 = 0xA000_0003;

    // A resolved path starts with `\\?\`, which has no place in a junction.
    let to = to.to_string_lossy();
    let shown: Vec<u16> = to.strip_prefix(r"\\?\").unwrap_or(&to).encode_utf16().collect();
    let target: Vec<u16> = r"\??\".encode_utf16().chain(shown.iter().copied()).collect();
    let (target_bytes, shown_bytes) = (target.len() * 2, shown.len() * 2);
    // Two names, each with a NUL after it, behind their four offsets and lengths.
    let names: Vec<u16> = target.iter().copied().chain([0]).chain(shown.iter().copied()).chain([0]).collect();
    let mut data = MOUNT_POINT.to_le_bytes().to_vec();
    for number in [names.len() * 2 + 8, 0, 0, target_bytes, target_bytes + 2, shown_bytes] {
        data.extend((number as u16).to_le_bytes());
    }
    data.extend(names.iter().flat_map(|unit| unit.to_le_bytes()));

    std::fs::create_dir(link)?;
    let folder = std::fs::OpenOptions::new()
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(link)?;
    let mut returned = 0;
    // SAFETY: the handle is open and the buffer is exactly as large as stated.
    let done = unsafe {
        DeviceIoControl(
            folder.as_raw_handle().cast(), FSCTL_SET_REPARSE_POINT, data.as_ptr().cast(), data.len() as u32,
            std::ptr::null_mut(), 0, &mut returned, std::ptr::null_mut(),
        )
    };
    if done == 0 {
        let why = io::Error::last_os_error();
        drop(folder);
        let _ = std::fs::remove_dir(link);
        return Err(why);
    }
    Ok(())
}
