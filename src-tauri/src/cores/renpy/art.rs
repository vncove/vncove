//! Ren'Py art extraction: loose images + RPA archive decode into managed gallery.

use std::path::{Path, PathBuf};

use super::compiled::{rpa_index, sanitize_rel, scan_roots};
use crate::art::{self, GalleryImage};
use crate::cores::ArtCtx;
use crate::game_files::GameFiles;

const MAX_ART_BYTES: u64 = 64 * 1024 * 1024;

const IMG_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];
/// Large titles exceed 2.5k easily; wardrobe must win over late-alphabet scene packs.
const DEFAULT_MAX_FILES: u32 = 6_000;
const HARD_MAX_FILES: u32 = 8_000;

/// Lower = extract earlier. Wardrobe layers beat scene-pack dumps so cast codes like `sor`
/// still land when the archive is huge and alphabetical order would starve them.
fn extract_priority(rel: &str) -> u8 {
    let rel = rel.replace('\\', "/").to_ascii_lowercase();
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    // art/character/<id>/(base|clothes|…)
    if let Some(i) = parts.iter().position(|p| *p == "character" || *p == "characters") {
        if parts.get(i + 2).is_some_and(|part| art::is_exact_sprite_part_folder(part)) {
            return 0;
        }
        if parts.get(i + 1).is_some() {
            return 1; // cast scene packs
        }
    }
    // images/sprites/<id>/…
    if let Some(i) = parts.iter().position(|p| *p == "sprites" || *p == "sprite") {
        if parts.get(i + 1).is_some() {
            return 0;
        }
    }
    if parts.iter().any(|p| *p == "cg" || *p == "cgs" || *p == "event" || *p == "events") {
        return 2;
    }
    3
}

fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| IMG_EXT.iter().any(|x| e.eq_ignore_ascii_case(x)))
        .unwrap_or(false)
}

fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    IMG_EXT
        .iter()
        .any(|ext| lower.ends_with(&format!(".{ext}")))
}

fn skip_loose_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("icon")
        || n.contains("favicon")
        || n.starts_with('.')
        || n.contains("cursor")
        || n == "window_icon.png"
}

fn keep_image(rel: &str, size: u64, minimum: u64) -> bool {
    size >= minimum || (size >= 32 && art::classify_category(rel) == "sprite")
}

fn unique_dest(files: &GameFiles, dest_root: &Path, rel: &Path, data: &[u8]) -> Option<PathBuf> {
    let mut dest = dest_root.join(rel);
    if !files.exists(&dest) {
        return Some(dest);
    }
    let stem = rel
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("img");
    let ext = rel
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("png");
    let parent = rel.parent().unwrap_or_else(|| Path::new(""));
    for n in 2u32..10_000 {
        if files.metadata(&dest).is_ok_and(|meta| meta.len() == data.len() as u64)
            && files.read(&dest).is_ok_and(|existing| existing == data)
        {
            return None;
        }
        let name = format!("{stem}_{n}.{ext}");
        dest = dest_root.join(parent).join(name);
        if !files.exists(&dest) {
            return Some(dest);
        }
    }
    None
}

fn write_image(files: &GameFiles, dest_root: &Path, rel: &Path, data: &[u8]) -> Result<bool, String> {
    let Some(dest) = unique_dest(files, dest_root, rel, data) else {
        return Ok(false);
    };
    if let Some(parent) = dest.parent() {
        files.create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    files.write(&dest, data).map_err(|e| e.to_string())?;
    Ok(true)
}

fn copy_image(files: &GameFiles, dest_root: &Path, rel: &Path, src: &Path) -> Result<bool, String> {
    let dest = dest_root.join(rel);
    if files.exists(&dest) {
        return write_image(files, dest_root, rel, &files.read(src).map_err(|err| err.to_string())?);
    }
    if let Some(parent) = dest.parent() {
        files.create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    files.copy(src, &dest).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Extract art assets from a Ren'Py install into the managed gallery.
pub fn extract(ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String> {
    let game_path = ctx.game_path;
    let dest_root = art::gallery_dir(ctx.app_data, ctx.game_id);
    // The game's own files, and the folder VNCove copies them to.
    let files = &GameFiles::title(game_path).and(&dest_root);
    if !files.is_dir(game_path) {
        return Err(format!("Install path missing: {}", game_path.display()));
    }

    let max_files = if ctx.max_files == 0 {
        DEFAULT_MAX_FILES
    } else {
        ctx.max_files.min(HARD_MAX_FILES)
    };

    let _ = files.remove_dir_all(&dest_root);
    files.create_dir_all(&dest_root).map_err(|e| e.to_string())?;

    let mut copied = 0u32;
    let mut rpa_seen = 0u32;

    let roots = scan_roots(game_path);

    let mut loose = Vec::new();
    for root in &roots {
        for entry in files
            .walk(root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(10))
            .filter_map(|e| e.ok())
            .take(24_000)
        {
            let p = entry.path();
            if !entry.file_type().is_file() || !is_image(p) {
                continue;
            }
            let name = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if skip_loose_name(&name) {
                continue;
            }
            let rel = p
                .strip_prefix(root)
                .ok()
                .and_then(|r| sanitize_rel(&r.to_string_lossy()))
                .unwrap_or_else(|| PathBuf::from(format!("loose/{name}")));
            let rel = if rel.components().count() == 1 {
                PathBuf::from("loose").join(&rel)
            } else {
                rel
            };
            let key = rel.to_string_lossy();
            if entry.metadata().is_ok_and(|meta| keep_image(&key, meta.len(), 2_500)) {
                loose.push((extract_priority(&key), rel, entry.into_path()));
            }
        }
    }
    loose.sort_unstable();
    for (_, rel, path) in loose {
        if copied >= max_files {
            break;
        }
        if matches!(copy_image(files, &dest_root, &rel, &path), Ok(true)) {
            copied += 1;
        }
    }

    for root in &roots {
        for entry in files
            .walk(root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(4))
            .filter_map(|e| e.ok())
        {
            if copied >= max_files {
                break;
            }
            let p = entry.path();
            if p.extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("rpa"))
                != Some(true)
            {
                continue;
            }
            rpa_seen += 1;
            let _ = extract_rpa_images(files, p, &dest_root, &mut copied, max_files);
        }
    }

    let gallery = art::list_gallery(ctx.app_data, ctx.game_id)?;
    if gallery.is_empty() {
        let mut msg = String::from("No images found to extract.");
        if rpa_seen > 0 {
            msg.push_str(&format!(
                " Saw {rpa_seen} .rpa archive(s) but could not decode image entries (try a standard Ren'Py RPA-2/3 pack)."
            ));
        } else {
            msg.push_str(
                " No loose images or .rpa files under game/. Confirm the title is a Ren'Py install.",
            );
        }
        return Err(msg);
    }
    Ok(gallery)
}

/// List previously extracted gallery images.
pub fn list(ctx: &ArtCtx<'_>) -> Result<Vec<GalleryImage>, String> {
    art::list_gallery(ctx.app_data, ctx.game_id)
}

fn extract_rpa_images(
    files: &GameFiles,
    rpa_path: &Path,
    dest_root: &Path,
    copied: &mut u32,
    max_files: u32,
) -> Result<u32, String> {
    let index = rpa_index(files, rpa_path).ok_or_else(|| "failed to read RPA index".to_string())?;
    let mut f = files.open(rpa_path).map_err(|e| e.to_string())?;
    let rpa_stem = rpa_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("rpa");

    let mut queue: Vec<_> = index
        .entries
        .into_iter()
        .filter(|e| is_image_name(&e.name))
        .filter(|e| {
            let base = Path::new(&e.name)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("image.png");
            !skip_loose_name(base)
        })
        .map(|e| (extract_priority(&e.name), e))
        .collect();
    queue.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.name.cmp(&b.1.name)));

    let mut written = 0u32;
    for (_, entry) in queue {
        if *copied >= max_files {
            break;
        }
        let base = Path::new(&entry.name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("image.png");

        let Some(data) = entry.read_from(&mut f, index.size, MAX_ART_BYTES) else {
            continue;
        };
        if !keep_image(&entry.name, data.len() as u64, 2_000) {
            continue;
        }

        let mut rel = sanitize_rel(&entry.name).unwrap_or_else(|| PathBuf::from(base));
        if rel.components().count() == 1 {
            rel = PathBuf::from(rpa_stem).join(&rel);
        }
        if matches!(write_image(files, dest_root, &rel, &data), Ok(true)) {
            *copied += 1;
            written += 1;
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::{extract, extract_priority, write_image, ArtCtx};
    use crate::game_files::GameFiles;
    use std::{fs, path::Path};

    #[test]
    fn identical_collisions_do_not_consume_gallery_slots() {
        let temp = tempfile::tempdir().unwrap();
        let rel = Path::new("sprites/face.png");
        let files = GameFiles::default().and(temp.path());
        assert!(write_image(&files, temp.path(), rel, b"one").unwrap());
        assert!(!write_image(&files, temp.path(), rel, b"one").unwrap());
        assert!(write_image(&files, temp.path(), rel, b"two").unwrap());
        assert!(!write_image(&files, temp.path(), rel, b"two").unwrap());
        assert_eq!(fs::read(temp.path().join("sprites/face_2.png")).unwrap(), b"two");
    }

    #[test]
    fn small_character_layers_survive_a_tight_loose_file_budget() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("game");
        fs::create_dir_all(root.join("characters/ada/brows")).unwrap();
        fs::write(root.join("background.png"), [0; 3000]).unwrap();
        fs::write(root.join("characters/ada/brows/open.png"), [0; 150]).unwrap();
        let gallery = extract(&ArtCtx {
            game_path: temp.path(), app_data: temp.path(), game_id: "test", max_files: 1,
        }).unwrap();
        assert_eq!(gallery.len(), 1);
        assert_eq!(gallery[0].name, "open.png");
        assert_eq!(gallery[0].category, "sprite");
    }

    #[test]
    fn wardrobe_extracts_before_scene_packs() {
        assert!(
            extract_priority("art/character/dor/base/casual_base_r.png")
                < extract_priority("art/character/dor/DorianEventA/01_Dorian.png")
        );
        assert!(
            extract_priority("art/character/dor/clothes/standing_top_vest_r.png")
                < extract_priority("art/character/pel/Pellam_Event/01_Base.png")
        );
        assert!(
            extract_priority("images/sprites/gorvan/pose.png")
                < extract_priority("images/cg/ending.png")
        );
        assert_eq!(extract_priority("art/character/dor/portrait/Dorian_A.png"), 0);
    }
}
