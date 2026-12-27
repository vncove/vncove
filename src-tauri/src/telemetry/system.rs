//! What a message says about this computer, and how VNCove tells a crash from a restart.

use super::message::{Computer, DISTRIBUTIONS, PROCESSORS};

/// The first part of a version number, or `other`.
fn major(version: &str) -> String {
    let first = version.trim().split('.').next().unwrap_or_default();
    let fine = (1..=4).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_digit());
    if fine { first.into() } else { "other".into() }
}

pub fn computer() -> Computer {
    let arch = std::env::consts::ARCH;
    let (system, system_version) = system();
    Computer {
        app_version: env!("CARGO_PKG_VERSION").into(),
        system: system.into(),
        system_version,
        processor: if PROCESSORS.contains(&arch) { arch } else { "other" }.into(),
    }
}

#[cfg(target_os = "macos")]
fn system() -> (&'static str, String) {
    ("macos", major(&sysctl(c"kern.osproductversion").unwrap_or_default()))
}

#[cfg(windows)]
fn system() -> (&'static str, String) {
    use windows_sys::Wdk::System::SystemServices::RtlGetVersion;
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut info = OSVERSIONINFOW { dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32, ..Default::default() };
    // SAFETY: the structure states its own size.
    let known = unsafe { RtlGetVersion(&mut info) } == 0;
    // Windows 11 still calls itself 10.0. Its builds start at 22000.
    let version = match info.dwBuildNumber {
        22000.. if known => "11",
        10000.. if known => "10",
        _ => "other",
    };
    ("windows", version.into())
}

#[cfg(target_os = "linux")]
fn system() -> (&'static str, String) {
    let file = crate::game_files::chosen::read_to_string(std::path::Path::new("/etc/os-release"));
    ("linux", distribution(&file.unwrap_or_default()))
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn system() -> (&'static str, String) {
    ("other", "other".into())
}

/// `ubuntu 24` from `/etc/os-release`. A distribution that isn't on the list is `other`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn distribution(file: &str) -> String {
    let value = |key: &str| {
        let line = file.lines().find_map(|line| line.trim().strip_prefix(key)?.strip_prefix('='));
        line.unwrap_or_default().trim_matches(['"', '\'']).to_lowercase()
    };
    let id = value("ID");
    let name = if id.starts_with("opensuse") { "opensuse" } else { &id };
    if name == "other" || !DISTRIBUTIONS.contains(&name) {
        return "other".into();
    }
    match major(&value("VERSION_ID")).as_str() {
        "other" => name.into(),
        number => format!("{name} {number}"),
    }
}

/// Differs after the computer restarted or the reader signed out, both of which close VNCove
/// without a crash. Kept on this computer only.
pub fn session() -> String {
    #[cfg(target_os = "macos")]
    return sysctl(c"kern.bootsessionuuid").unwrap_or_default();
    #[cfg(target_os = "linux")]
    {
        let boot = std::path::Path::new("/proc/sys/kernel/random/boot_id");
        let boot = crate::game_files::chosen::read_to_string(boot).unwrap_or_default();
        return format!("{} {}", boot.trim(), std::env::var("XDG_SESSION_ID").unwrap_or_default());
    }
    #[cfg(windows)]
    {
        // SAFETY: takes no arguments and can't fail.
        let up = unsafe { windows_sys::Win32::System::SystemInformation::GetTickCount64() } / 1000;
        return (chrono::Utc::now().timestamp() - up as i64).to_string();
    }
    #[allow(unreachable_code)]
    String::new()
}

/// Windows only has the time it started, worked out from two clocks that drift apart a little.
pub fn same_session(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        return matches!((a.parse::<i64>(), b.parse::<i64>()), (Ok(a), Ok(b)) if (a - b).abs() < 120);
    }
    a == b
}

#[cfg(target_os = "macos")]
fn sysctl(name: &std::ffi::CStr) -> Option<String> {
    let mut buffer = [0u8; 128];
    let mut len = buffer.len();
    // SAFETY: the call writes at most `len` bytes to the buffer and sets `len` to how many it wrote.
    let result = unsafe {
        libc::sysctlbyname(name.as_ptr(), buffer.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0)
    };
    if result != 0 {
        return None;
    }
    let text = std::ffi::CStr::from_bytes_until_nul(&buffer[..len]).ok()?;
    Some(text.to_str().ok()?.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::message::{allowed, build, Channel, Event, Feature};
    use super::*;

    #[test]
    fn this_computer_can_be_described() {
        let computer = computer();
        let event = Event::FeatureOpened(Feature::Journal);
        let made = build(&event, uuid::Uuid::new_v4(), Channel::Test, &computer, 0);
        assert!(made.is_some_and(|m| allowed(&m).is_some()), "{computer:?}");
        if cfg!(any(target_os = "macos", windows)) {
            assert_ne!(computer.system_version, "other");
        }
    }

    #[test]
    fn a_session_is_the_same_until_a_restart() {
        assert!(!session().trim().is_empty());
        assert!(same_session(&session(), &session()));
        assert!(!same_session(&session(), "1"));
        assert!(!same_session(&session(), ""));
    }

    #[test]
    fn a_rare_distribution_is_not_named() {
        for (file, name) in [
            ("NAME=\"Ubuntu\"\nID=ubuntu\nVERSION_ID=\"24.04\"\n", "ubuntu 24"),
            ("ID=arch\nBUILD_ID=rolling\n", "arch"),
            ("ID=\"opensuse-tumbleweed\"\nVERSION_ID=\"20261220\"\n", "opensuse"),
            ("ID=anas-own-linux\nVERSION_ID=\"1\"\n", "other"),
            ("ID=debian\nVERSION_ID=\"trixie/sid\"\n", "debian"),
            ("", "other"),
        ] {
            assert_eq!(distribution(file), name);
        }
    }
}
