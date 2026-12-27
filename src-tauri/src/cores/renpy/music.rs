//! Ren'Py music extraction: loose audio + RPA archive decode into managed music shelf.

use std::path::{Path, PathBuf};

use super::compiled::{rpa_index, sanitize_rel, scan_roots};
use crate::cores::MusicCtx;
use crate::game_files::GameFiles;
use crate::music::{self, TrackItem};

const DEFAULT_MAX_FILES: u32 = 1_000;
const MAX_AUDIO_BYTES: u64 = 256 * 1024 * 1024;

fn skip_loose_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with('.') || n.contains("cursor")
}

fn unique_dest(files: &GameFiles, dest_root: &Path, rel: &Path) -> PathBuf {
    let mut dest = dest_root.join(rel);
    if !files.exists(&dest) {
        return dest;
    }
    let stem = rel
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("track");
    let ext = rel
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("ogg");
    let parent = rel.parent().unwrap_or_else(|| Path::new(""));
    for n in 2u32..10_000 {
        let name = format!("{stem}_{n}.{ext}");
        dest = dest_root.join(parent).join(name);
        if !files.exists(&dest) {
            return dest;
        }
    }
    dest
}

fn write_audio(files: &GameFiles, dest_root: &Path, rel: &Path, data: &[u8]) -> Result<PathBuf, String> {
    let dest = unique_dest(files, dest_root, rel);
    if let Some(parent) = dest.parent() {
        files.create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    files.write(&dest, data).map_err(|e| e.to_string())?;
    Ok(dest)
}

fn copy_audio(files: &GameFiles, dest_root: &Path, rel: &Path, src: &Path) -> Result<PathBuf, String> {
    let dest = unique_dest(files, dest_root, rel);
    if let Some(parent) = dest.parent() {
        files.create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    files.copy(src, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Extract music and audio assets from a Ren'Py install into the managed music shelf.
pub fn extract(ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
    let game_path = ctx.game_path;
    let dest_root = music::staging_dir(ctx.app_data, ctx.game_id);
    // The game's own files, and the folder VNCove copies them to.
    let files = &GameFiles::title(game_path).and(&dest_root);
    if !files.is_dir(game_path) {
        return Err(format!("Install path missing: {}", game_path.display()));
    }

    let max_files = if ctx.max_files == 0 {
        DEFAULT_MAX_FILES
    } else {
        ctx.max_files.min(5_000)
    };

    // Extract into a staging folder and only swap it in on success, so a failed or
    // empty re-extract never destroys the shelf the reader already has.
    let live_root = music::music_dir(ctx.app_data, ctx.game_id);
    let _ = files.remove_dir_all(&dest_root);
    files.create_dir_all(&dest_root).map_err(|e| e.to_string())?;

    let mut copied = 0u32;
    let mut rpa_seen = 0u32;

    let roots = scan_roots(game_path);

    // 1. Loose files pass
    for root in &roots {
        for entry in files
            .walk(root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(10))
            .filter_map(|e| e.ok())
            .take(24_000)
        {
            if copied >= max_files {
                break;
            }
            let p = entry.path();
            if !entry.file_type().is_file() || !music::is_audio(p) {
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

            let file_size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            let rel_str = p
                .strip_prefix(root)
                .map(|r| r.to_string_lossy().into_owned())
                .unwrap_or_else(|_| name.clone());

            let category = music::classify_category(&rel_str, file_size);
            if !ctx.include_voice && category == "voice" {
                continue;
            }
            // Skip tiny loose audio fragments (< 10KB)
            if file_size < 10_000 && category != "vocal" && category != "bgm" {
                continue;
            }

            let rel = sanitize_rel(&rel_str).unwrap_or_else(|| PathBuf::from(format!("loose/{name}")));
            let rel = if rel.components().count() == 1 {
                PathBuf::from("loose").join(&rel)
            } else {
                rel
            };
            if copy_audio(files, &dest_root, &rel, p).is_ok() {
                copied += 1;
            }
        }
    }

    // 2. RPA archives pass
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
            let _ = extract_rpa_music(files, p, &dest_root, &mut copied, max_files, ctx.include_voice);
        }
    }

    if copied == 0 {
        let _ = files.remove_dir_all(&dest_root);
        let mut msg = String::from("No audio tracks found to extract.");
        if rpa_seen > 0 {
            msg.push_str(&format!(
                " Saw {rpa_seen} .rpa archive(s) but found no readable audio in them. If this game is voice-only, turn on voice clips and try again."
            ));
        } else {
            msg.push_str(" No loose audio or .rpa archives were found in the install folder.");
        }
        return Err(msg);
    }

    music::replace_shelf(&dest_root, &live_root)?;

    music::list_music(ctx.app_data, ctx.game_id)
}

/// List previously extracted music tracks.
pub fn list(ctx: &MusicCtx<'_>) -> Result<Vec<TrackItem>, String> {
    music::list_music(ctx.app_data, ctx.game_id)
}

fn extract_rpa_music(
    files: &GameFiles,
    rpa_path: &Path,
    dest_root: &Path,
    copied: &mut u32,
    max_files: u32,
    include_voice: bool,
) -> Result<u32, String> {
    let index = rpa_index(files, rpa_path).ok_or_else(|| "failed to read RPA index".to_string())?;
    let mut f = files.open(rpa_path).map_err(|e| e.to_string())?;
    let rpa_stem = rpa_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("rpa");

    let mut written = 0u32;
    for entry in index.entries {
        if *copied >= max_files {
            break;
        }
        if !music::is_audio_name(&entry.name) {
            continue;
        }
        let total_size = entry.total_size();
        let cat = music::classify_category(&entry.name, total_size);
        if !include_voice && cat == "voice" {
            continue;
        }
        // Skip tiny audio fragments (< 10KB) if not vocal/bgm
        if total_size < 10_000 && cat != "vocal" && cat != "bgm" {
            continue;
        }

        let base = Path::new(&entry.name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("track.ogg");
        if skip_loose_name(base) {
            continue;
        }

        let Some(data) = entry.read_from(&mut f, index.size, MAX_AUDIO_BYTES) else {
            continue;
        };

        let clean_rel = sanitize_rel(&entry.name).unwrap_or_else(|| PathBuf::from(base));
        let dest_rel = PathBuf::from(rpa_stem).join(clean_rel);
        if write_audio(files, dest_root, &dest_rel, &data).is_ok() {
            *copied += 1;
            written += 1;
        }
    }

    Ok(written)
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use super::*;
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    fn push_pickle_int(out: &mut Vec<u8>, v: u64) {
        // LONG1 (0x8a): 8-byte little-endian signed integer.
        out.push(0x8a);
        out.push(8);
        out.extend_from_slice(&(v as i64).to_le_bytes());
    }

    /// Build a minimal RPA archive holding `files`, with every offset/length XORed by `key`.
    pub(in crate::cores::renpy) fn write_rpa(path: &Path, magic: &str, key: u64, files: &[(&str, &[u8])]) {
        let header_len = if magic == "RPA-3.2" { 7 + 1 + 16 + 1 + 8 + 1 + 8 + 1 } else { 7 + 1 + 16 + 1 + 8 + 1 };
        let mut body: Vec<u8> = Vec::new();
        let mut pickled: Vec<u8> = vec![0x80, 0x02, b'}', b'(']; // PROTO 2, EMPTY_DICT, MARK
        for (name, data) in files {
            let off = (header_len + body.len()) as u64;
            body.extend_from_slice(data);
            // BINUNICODE (0x58) + u32 len + utf8
            pickled.push(0x58);
            pickled.extend_from_slice(&(name.len() as u32).to_le_bytes());
            pickled.extend_from_slice(name.as_bytes());
            // EMPTY_LIST, (off ^ key, len ^ key, b""), TUPLE3, APPEND
            pickled.push(b']');
            push_pickle_int(&mut pickled, off ^ key);
            push_pickle_int(&mut pickled, (data.len() as u64) ^ key);
            pickled.extend_from_slice(&[b'C', 0]); // SHORT_BINBYTES len=0
            pickled.push(0x87); // TUPLE3
            pickled.push(b'a'); // APPEND
        }
        pickled.extend_from_slice(&[b'u', b'.']); // SETITEMS, STOP
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(&pickled).unwrap();
        let zindex = enc.finish().unwrap();

        let index_off = (header_len + body.len()) as u64;
        let header = if magic == "RPA-3.2" {
            format!("RPA-3.2 {index_off:016x} {:08x} {key:08x}\n", 0x1234u32)
        } else {
            format!("RPA-3.0 {index_off:016x} {key:08x}\n")
        };
        assert_eq!(header.len(), header_len);
        let mut out = header.into_bytes();
        out.extend_from_slice(&body);
        out.extend_from_slice(&zindex);
        fs::write(path, out).unwrap();
    }

    fn ctx<'a>(game: &'a Path, data: &'a Path, include_voice: bool) -> MusicCtx<'a> {
        MusicCtx {
            game_path: game,
            app_data: data,
            game_id: "g1",
            max_files: 0,
            include_voice,
        }
    }

    #[test]
    fn extracts_loose_and_archived_audio_and_skips_voice() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let game_dir = game.path().join("game");
        fs::create_dir_all(game_dir.join("audio/bgm")).unwrap();
        fs::write(game_dir.join("audio/bgm/town.ogg"), vec![7u8; 20_000]).unwrap();

        let theme = vec![1u8; 30_000];
        let line = vec![2u8; 30_000];
        write_rpa(
            &game_dir.join("archive.rpa"),
            "RPA-3.0",
            0xDEADBEEF,
            &[("music/main_theme.ogg", &theme), ("voice/a001.ogg", &line), ("images/bg.png", b"png")],
        );

        let tracks = extract(&ctx(game.path(), data.path(), false)).unwrap();
        let names: Vec<&str> = tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert!(names.contains(&"town.ogg"));
        assert!(names.contains(&"main_theme.ogg"));
        let theme_track = tracks.iter().find(|t| t.name == "main_theme.ogg").unwrap();
        assert_eq!(fs::read(&theme_track.path).unwrap(), theme);
        assert!(!music::staging_dir(data.path(), "g1").exists());

        let with_voice = extract(&ctx(game.path(), data.path(), true)).unwrap();
        assert_eq!(with_voice.len(), 3);
        assert!(with_voice.iter().any(|t| t.category == "voice"));
    }

    /// Some games' audio is in an archive inside the app, deeper than a walk of the app reaches.
    #[test]
    fn a_mac_app_added_directly_has_the_music_its_folder_has() {
        let folder = tempfile::tempdir().unwrap();
        let app = folder.path().join("Title.app");
        let game_dir = app.join("Contents/Resources/autorun/game");
        fs::create_dir_all(&game_dir).unwrap();
        let song = vec![9u8; 40_000];
        write_rpa(&game_dir.join("audio.rpa"), "RPA-3.0", 0x42424242, &[("bgm/song.ogg", &song)]);

        for title in [folder.path(), app.as_path()] {
            let data = tempfile::tempdir().unwrap();
            let tracks = extract(&ctx(title, data.path(), false)).expect("tracks");
            assert_eq!(tracks.len(), 1, "{}", title.display());
        }
    }

    #[test]
    fn reads_rpa_32_key_from_fourth_header_field() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let game_dir = game.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();
        let song = vec![9u8; 40_000];
        write_rpa(&game_dir.join("bgm.rpa"), "RPA-3.2", 0x42424242, &[("bgm/song.ogg", &song)]);

        let tracks = extract(&ctx(game.path(), data.path(), false)).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(fs::read(&tracks[0].path).unwrap(), song);
    }

    #[test]
    fn failed_reextract_keeps_the_existing_shelf() {
        let game = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let game_dir = game.path().join("game");
        fs::create_dir_all(game_dir.join("bgm")).unwrap();
        fs::write(game_dir.join("bgm/a.ogg"), vec![7u8; 20_000]).unwrap();
        assert_eq!(extract(&ctx(game.path(), data.path(), false)).unwrap().len(), 1);

        // The audio disappears from the install (e.g. moved drive); re-extract fails...
        fs::remove_file(game_dir.join("bgm/a.ogg")).unwrap();
        assert!(extract(&ctx(game.path(), data.path(), false)).is_err());
        // ...but the previously extracted track is still on the shelf.
        assert_eq!(music::list_music(data.path(), "g1").unwrap().len(), 1);
    }
}
