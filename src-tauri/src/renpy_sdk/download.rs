//! Download + unpack official Ren'Py SDK zips into the managed SDKs root.
#![allow(clippy::disallowed_methods, reason = "works on Ren’Py’s own SDKs, which games can only read")]

use serde::Serialize;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use zip::ZipArchive;

use super::catalog::{download_url_for, is_allowed_version, sha256_for};
use super::{find_launcher, sdks_root, RenpySdk};

static DOWNLOAD_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Serialize)]
pub struct DownloadProgress {
    pub version: String,
    pub phase: String,
    pub done: u64,
    pub total: u64,
    pub message: String,
}

/// Download a curated SDK version into managed storage and return its record.
pub fn download_sdk(emit: impl Fn(DownloadProgress), app_data: &Path, version: &str) -> Result<RenpySdk, String> {
    if !is_allowed_version(version) {
        return Err(format!(
            "Version {version} is not in VNCove’s curated catalog. Add a folder manually if you need another build."
        ));
    }

    let expected_sha256 = sha256_for(version)
        .ok_or_else(|| format!("VNCove has no checksum for Ren’Py {version}, so it can’t be verified."))?;

    let _guard = DOWNLOAD_LOCK
        .lock()
        .map_err(|_| "Another SDK download is in progress.".to_string())?;

    let root = sdks_root(app_data);
    fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let dest_name = format!("renpy-{version}");
    let dest = root.join(&dest_name);
    if dest.exists() && find_launcher(&dest).is_some() {
        // The reader can ask twice, in Settings and where a game needs it. The second one waits above.
        return Ok(super::sdk_from_path(&dest));
    }
    // Clean partial install
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }

    let staging = root.join(format!(".download-{version}"));
    if staging.exists() {
        let _ = fs::remove_dir_all(&staging);
    }
    fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let zip_path = staging.join(format!("renpy-{version}-sdk.zip"));
    let url = download_url_for(version);

    emit(
        DownloadProgress {
            version: version.into(),
            phase: "download".into(),
            done: 0,
            total: 0,
            message: format!("Downloading Ren’Py {version}…"),
        },
    );

    // Blocking HTTP — command already runs off the UI thread via Tauri async runtime.
    let client = reqwest::blocking::Client::builder()
        .user_agent(format!(
            "VNCove/{} (Ren'Py SDK download; +https://github.com/)",
            env!("CARGO_PKG_VERSION")
        ))
        .timeout(std::time::Duration::from_secs(60 * 30))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))?;

    let mut resp = client
        .get(&url)
        .send()
        .map_err(|e| format!("Download failed: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Download failed (HTTP {}). URL: {url}",
            resp.status()
        ));
    }
    let total = resp.content_length().unwrap_or(0);
    let mut file = File::create(&zip_path).map_err(|e| e.to_string())?;
    let mut done = 0u64;
    let mut last_emit = 0u64;
    let mut hasher = Sha256::new();
    loop {
        let mut buf = [0u8; 64 * 1024];
        let n = io::Read::read(&mut resp, &mut buf).map_err(|e| format!("Download read: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        hasher.update(&buf[..n]);
        done += n as u64;
        if done.saturating_sub(last_emit) > 2 * 1024 * 1024 || done == total {
            last_emit = done;
            emit(
                DownloadProgress {
                    version: version.into(),
                    phase: "download".into(),
                    done,
                    total,
                    message: if total > 0 {
                        format!(
                            "Downloading Ren’Py {version} · {} / {} MB",
                            done / (1024 * 1024),
                            total / (1024 * 1024)
                        )
                    } else {
                        format!(
                            "Downloading Ren’Py {version} · {} MB…",
                            done / (1024 * 1024)
                        )
                    },
                },
            );
        }
    }
    file.flush().map_err(|e| e.to_string())?;
    drop(file);

    if let Err(e) = check_sha256(hasher, expected_sha256) {
        let _ = fs::remove_dir_all(&staging);
        return Err(e);
    }

    emit(
        DownloadProgress {
            version: version.into(),
            phase: "extract".into(),
            done: 0,
            total: 1,
            message: format!("Unpacking Ren’Py {version}…"),
        },
    );

    let extract_tmp = staging.join("unpack");
    fs::create_dir_all(&extract_tmp).map_err(|e| e.to_string())?;
    extract_zip(&zip_path, &extract_tmp)?;

    let sdk_src = find_extracted_sdk_root(&extract_tmp)
        .ok_or_else(|| "Could not find Ren’Py launcher inside the download.".to_string())?;

    // Move into final managed name
    if dest.exists() {
        let _ = fs::remove_dir_all(&dest);
    }
    fs::rename(&sdk_src, &dest).or_else(|_| {
        // Cross-device fallback
        super::copy_dir_recursive(&sdk_src, &dest)?;
        let _ = fs::remove_dir_all(&sdk_src);
        Ok::<(), String>(())
    })?;

    // Clean staging
    let _ = fs::remove_dir_all(&staging);

    if find_launcher(&dest).is_none() {
        let _ = fs::remove_dir_all(&dest);
        return Err("Unpacked SDK is missing renpy.sh / renpy.app / renpy.exe.".into());
    }

    // Clear macOS quarantine so launcher can run without Gatekeeper blocks
    #[cfg(target_os = "macos")]
    {
        let _ = crate::tool::tool("xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(&dest)
            .status();
    }

    emit(
        DownloadProgress {
            version: version.into(),
            phase: "done".into(),
            done: 1,
            total: 1,
            message: format!("Ren’Py {version} ready"),
        },
    );

    Ok(super::sdk_from_path(&dest))
}

/// Refuse a download that is not byte-for-byte the release VNCove expects.
fn check_sha256(hasher: Sha256, expected: &str) -> Result<(), String> {
    let actual: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if actual == expected {
        Ok(())
    } else {
        Err("The Ren’Py download didn’t match its official checksum, so it was deleted. Try again later.".into())
    }
}

fn extract_zip(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("Open zip: {e}"))?;
    let archive_bytes = file.metadata().map_err(|e| e.to_string())?.len();
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Read zip: {e}"))?;
    let mut budget = crate::scanner::UnpackBudget::new(archive_bytes, archive.len())?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Zip entry: {e}"))?;
        let name = entry
            .enclosed_name()
            .ok_or_else(|| "Unsafe path in SDK zip".to_string())?
            .to_owned();
        let out = dest.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let mut outfile = File::create(&out).map_err(|e| e.to_string())?;
            budget.copy(&mut entry, &mut outfile)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Some(mode) = entry.unix_mode() {
                    let _ = fs::set_permissions(&out, fs::Permissions::from_mode(mode));
                }
            }
        }
    }
    Ok(())
}

/// Find folder that contains the Ren'Py launcher after unpack.
fn find_extracted_sdk_root(unpack: &Path) -> Option<PathBuf> {
    if find_launcher(unpack).is_some() {
        return Some(unpack.to_path_buf());
    }
    // Typical: renpy-x.y.z-sdk/
    if let Ok(rd) = fs::read_dir(unpack) {
        let mut dirs: Vec<PathBuf> = rd
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in &dirs {
            if find_launcher(d).is_some() {
                return Some(d.clone());
            }
            // one more level
            if let Ok(rd2) = fs::read_dir(d) {
                for e in rd2.filter_map(|x| x.ok()) {
                    let p = e.path();
                    if p.is_dir() && find_launcher(&p).is_some() {
                        return Some(p);
                    }
                }
            }
        }
        // single top dir even if launcher check failed deeper
        if dirs.len() == 1 {
            return Some(dirs.remove(0));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_must_match_its_checksum() {
        const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(check_sha256(Sha256::new_with_prefix("abc"), ABC).is_ok());
        assert!(check_sha256(Sha256::new_with_prefix("abd"), ABC).is_err());
    }

    #[test]
    fn an_sdk_that_is_already_there_is_used() {
        let data = tempfile::tempdir().unwrap();
        let sdk = sdks_root(data.path()).join("renpy-8.5.3");
        fs::create_dir_all(&sdk).unwrap();
        for launcher in ["renpy.sh", "renpy.exe"] {
            fs::write(sdk.join(launcher), "x").unwrap();
        }
        let found = download_sdk(|_| panic!("nothing to download"), data.path(), "8.5.3").unwrap();
        assert_eq!(found.path, sdk.to_string_lossy());
    }

    /// `VNCOVE_SDK_ZIP_DIR=<folder with 8.5.3.zip, …> cargo test official_sdk -- --ignored`
    #[test]
    #[ignore = "needs the real SDK downloads"]
    fn official_sdk_zips_match_and_unpack() {
        let dir = PathBuf::from(std::env::var("VNCOVE_SDK_ZIP_DIR").unwrap());
        for version in ["8.5.3", "8.3.7", "8.1.3", "7.8.3"] {
            let zip = dir.join(format!("{version}.zip"));
            let hasher = Sha256::new_with_prefix(fs::read(&zip).unwrap());
            check_sha256(hasher, sha256_for(version).unwrap()).unwrap();
            let out = tempfile::tempdir().unwrap();
            extract_zip(&zip, out.path()).unwrap();
            assert!(find_extracted_sdk_root(out.path()).is_some(), "{version}");
        }
    }
}
