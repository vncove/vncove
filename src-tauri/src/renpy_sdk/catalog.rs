//! Curated Ren'Py SDK catalog offered for in-app download.
//!
//! Strategy (keep the list short — users should not wade through every release):
//! - **Current**: latest stable 8.x for new titles
//! - **Durable**: one slightly older 8.x still common in the wild (itch / Patreon builds)
//! - **Bridge**: one mid-8.x when “current” breaks a game’s assumptions
//! - **Legacy**: last Ren’Py 7 (Python 2) line for older projects
//!
//! All packages are official `renpy.org` universal SDK zips.

use serde::Serialize;
use std::path::Path;

use super::{list_sdks, parse_version_label};

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SdkTier {
    /// Best default for most current titles.
    Current,
    /// Recent-but-not-bleeding; often ships with 2023–2025 builds.
    Durable,
    /// Mid 8.x when a game expects earlier 8.x behavior.
    Bridge,
    /// Ren’Py 7 / Python 2 era.
    Legacy,
}

#[derive(Debug, Clone, Serialize)]
pub struct SdkCatalogEntry {
    pub version: String,
    pub label: String,
    pub blurb: String,
    pub tier: SdkTier,
    /// Approximate download size (SDK zip), for UI expectations.
    pub approx_mb: u32,
    pub download_url: String,
    pub installed: bool,
    pub installed_id: Option<String>,
    pub installed_path: Option<String>,
}

/// Official zip — works on macOS, Windows, and Linux (launcher scripts inside).
pub fn download_url_for(version: &str) -> String {
    format!("https://www.renpy.org/dl/{version}/renpy-{version}-sdk.zip")
}

/// SHA-256 of each official SDK zip, from `https://www.renpy.org/dl/<version>/checksums.txt`.
/// Every version in [`base_catalog`] needs one; a download without a match is refused.
pub fn sha256_for(version: &str) -> Option<&'static str> {
    Some(match version {
        "8.5.3" => "ff57648f9c04f27e381c48af6d8e3ee3cdec296bed4d3831f47f09b0a71b505e",
        "8.3.7" => "7722e17aed8c174307c1e69d087d74ef009bc164a4de4830149794f8da3f7ecf",
        "8.1.3" => "9e5a0763dd15ebc24c4a08d9766bc826676d1dd35a727610f5746ba6c6e568ec",
        "7.8.3" => "f6f8d48f460120693b48d0895b6eb3818204b48823547a8e9534967a34d856fc",
        _ => return None,
    })
}

/// Static curated set. Bump “current” when Ren’Py ships a new stable you want defaulted.
fn base_catalog() -> Vec<(&'static str, SdkTier, &'static str, u32)> {
    vec![
        (
            "8.5.3",
            SdkTier::Current,
            "Latest stable Ren’Py 8. Best first pick for titles built recently.",
            140,
        ),
        (
            "8.3.7",
            SdkTier::Durable,
            "Still a common ship line for 2023–2025 itch and Patreon builds.",
            130,
        ),
        (
            "8.1.3",
            SdkTier::Bridge,
            "Earlier 8.x when a game regresses on newer runtimes.",
            120,
        ),
        (
            "7.8.3",
            SdkTier::Legacy,
            "Last Ren’Py 7 (Python 2) line for older game.rpa projects.",
            155,
        ),
    ]
}

/// The versions that VNCove can download.
pub fn catalog_versions() -> impl Iterator<Item = &'static str> {
    base_catalog().into_iter().map(|(version, ..)| version)
}

/// An SDK that VNCove can download.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SdkDownload {
    pub version: String,
    pub approx_mb: u32,
}

pub fn sdk_download(version: &str) -> Option<SdkDownload> {
    let (_, _, _, approx_mb) = base_catalog().into_iter().find(|entry| entry.0 == version)?;
    Some(SdkDownload { version: version.into(), approx_mb })
}

pub fn catalog_entries(app_data: &Path) -> Vec<SdkCatalogEntry> {
    let installed = list_sdks(app_data);
    base_catalog()
        .into_iter()
        .map(|(version, tier, blurb, approx_mb)| {
            let match_inst = installed.iter().find(|s| {
                s.version.as_deref() == Some(version)
                    || s.id == format!("renpy-{version}")
                    || s.id == format!("renpy-{version}-sdk")
                    || parse_version_label(&s.id).as_deref() == Some(version)
            });
            let label = match tier {
                SdkTier::Current => format!("Ren’Py {version} · Current"),
                SdkTier::Durable => format!("Ren’Py {version} · Durable"),
                SdkTier::Bridge => format!("Ren’Py {version} · Bridge"),
                SdkTier::Legacy => format!("Ren’Py {version} · Legacy"),
            };
            SdkCatalogEntry {
                version: version.into(),
                label,
                blurb: blurb.into(),
                tier,
                approx_mb,
                download_url: download_url_for(version),
                installed: match_inst.is_some(),
                installed_id: match_inst.map(|s| s.id.clone()),
                installed_path: match_inst.map(|s| s.path.clone()),
            }
        })
        .collect()
}

/// Validate a version string for download (digit.digit… only).
pub fn is_allowed_version(version: &str) -> bool {
    if version.is_empty() || version.len() > 16 {
        return false;
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() < 2 || parts.len() > 4 {
        return false;
    }
    parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        && base_catalog().iter().any(|(v, _, _, _)| *v == version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_offered_sdk_has_a_pinned_checksum() {
        for (version, ..) in base_catalog() {
            let sum = sha256_for(version).unwrap_or_else(|| panic!("no checksum for {version}"));
            assert_eq!(sum.len(), 64);
            assert!(sum.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
        }
        assert_eq!(sha256_for("9.9.9"), None);
    }

    #[test]
    fn legacy_sdk_catalog_reports_accurate_download_size() {
        let entry = base_catalog()
            .into_iter()
            .find(|(v, ..)| *v == "7.8.3")
            .expect("7.8.3 catalog entry");
        assert_eq!(entry.3, 155);
    }
}
