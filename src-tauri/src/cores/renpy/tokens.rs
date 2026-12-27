//! Which saves Ren'Py loads without asking. Since 7.6 and 8.1 it signs each save with a key it
//! keeps in the `tokens` folder beside its saves, and asks before loading one signed elsewhere,
//! because a save can run code. Every sandbox has a `tokens` folder, and so a key, of its own.

use std::collections::BTreeSet;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

use crate::game_files::GameFiles;

/// Far more than these files need. A game can write its own.
const MAX_TEXT: u64 = 1 << 20;

fn keys_file(saves_root: &Path) -> PathBuf {
    saves_root.join("tokens").join("security_keys.txt")
}

/// The public keys in a `security_keys.txt`: Ren'Py's own, and those the reader accepted.
fn trusted_keys(text: &str) -> BTreeSet<&str> {
    let key = |line| match Vec::from_iter(str::split_whitespace(line))[..] {
        ["signing-key", _, public] | ["verifying-key", public] => Some(public),
        _ => None,
    };
    let is_base64 = |key: &&str| key.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
    text.lines().filter_map(key).filter(is_base64).collect()
}

/// A key like the one Ren'Py makes for itself, as a line of its `security_keys.txt`.
fn new_signing_key() -> Option<String> {
    use p256::elliptic_curve::Generate;
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey};
    let base64 = |der: &[u8]| base64::Engine::encode(&base64::prelude::BASE64_STANDARD, der);
    let secret = p256::SecretKey::generate();
    let public = secret.public_key().to_public_key_der().ok()?;
    Some(format!("signing-key {} {}\n", base64(secret.to_pkcs8_der().ok()?.as_bytes()), base64(public.as_bytes())))
}

fn read_text(files: &GameFiles, path: &Path) -> std::io::Result<String> {
    let mut text = String::new();
    files.open(path)?.take(MAX_TEXT).read_to_string(&mut text)?;
    Ok(text)
}

/// Let a title load, inside its sandbox, the saves that Ren'Py already loads without asking on this
/// computer. Only public keys are passed on: a sandboxed game can't sign for the reader's Ren'Py.
pub(super) fn trust_own_saves(files: &GameFiles, sandbox_saves: &Path, own_saves: Option<&Path>) -> std::io::Result<()> {
    let read = |files: &GameFiles, saves: &Path| match read_text(files, &keys_file(saves)) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        text => text,
    };
    let own = own_saves.map_or(Ok(String::new()), |saves| read(&GameFiles::default().and(saves), saves))?;
    let mut text = read(files, sandbox_saves)?;
    let mut new: Vec<String> =
        trusted_keys(&own).difference(&trusted_keys(&text)).map(|key| format!("verifying-key {key}\n")).collect();
    // Ren'Py up to 8.3 loads anything without asking if the file holds no key to sign with. Without
    // a file it makes one itself.
    let signs = |line: &str| matches!(Vec::from_iter(line.split_whitespace())[..], ["signing-key", _, _]);
    if !(text.is_empty() && new.is_empty() || text.lines().any(signs)) {
        new.insert(0, new_signing_key().ok_or_else(|| std::io::Error::other("could not make a key"))?);
    }
    if new.is_empty() {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.extend(new);
    let file = keys_file(sandbox_saves);
    files.create_dir_all(file.parent().unwrap_or(sandbox_saves))?;
    files.write(&file, text.as_bytes())
}

/// Whether Ren'Py would ask before it loads this save of the title that saves in `save_dir`.
pub(super) fn asks_before_loading(files: &GameFiles, save: &Path, save_dir: &Path) -> bool {
    let (Some(saves_root), Some(title)) = (save_dir.parent(), save_dir.file_name().and_then(|name| name.to_str())) else {
        return false;
    };
    let Some(mut zip) = files.open(save).ok().and_then(|file| zip::ZipArchive::new(file).ok()) else {
        return false;
    };
    let mut signatures = String::new();
    if let Ok(entry) = zip.by_name("signatures") {
        let _ = entry.take(MAX_TEXT).read_to_string(&mut signatures);
    }
    let signer = |line| {
        let mut words = str::split_whitespace(line);
        words.next().filter(|word| *word == "signature").and(words.next())
    };
    let signers: Vec<_> = signatures.lines().filter_map(signer).collect();
    if signers.is_empty() {
        // Ren'Py signs saves from before it had keys, when it first runs a title in a place.
        let ran = read_text(files, &saves_root.join("tokens").join("upgraded.txt"));
        return ran.is_ok_and(|ran| ran.lines().any(|name| name == title));
    }
    let keys = read_text(files, &keys_file(saves_root)).unwrap_or_default();
    let trusted = trusted_keys(&keys);
    !signers.iter().any(|signer| trusted.contains(signer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    pub(crate) fn write_save(path: &Path, signatures: Option<&str>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut zip = zip::ZipWriter::new(fs::File::create(path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("log", options).unwrap();
        zip.write_all(b"log").unwrap();
        if let Some(signatures) = signatures {
            zip.start_file("signatures", options).unwrap();
            zip.write_all(signatures.as_bytes()).unwrap();
        }
        zip.finish().unwrap();
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn a_sandbox_trusts_what_the_reader_already_trusts_and_nothing_else() {
        let temp = tempfile::tempdir().unwrap();
        let (own, inside) = (temp.path().join("own"), temp.path().join("sandbox/RenPy"));
        let files = GameFiles::default().and(&temp.path().join("sandbox"));
        let save = |name: &str, signatures: Option<&str>| {
            let path = inside.join("Title").join(name);
            write_save(&path, signatures);
            path
        };
        let by_reader = save("1.save", Some("signature T1dO sig=\n"));
        let accepted = save("2.save", Some("signature eA== sig=\nsignature UEhPTkU= sig=\n"));
        let stranger = save("3.save", Some(" signature\tRVZJTA==  sig=\r\n"));
        // From before Ren'Py signed them: it signs those itself.
        let unsigned = save("4.save", None);
        let asks = |save: &Path| asks_before_loading(&files, save, &inside.join("Title"));

        // Nothing is known of the reader's own Ren'Py.
        trust_own_saves(&files, &inside, Some(&own)).unwrap();
        trust_own_saves(&files, &inside, None).unwrap();
        assert!(asks(&by_reader) && asks(&accepted) && asks(&stranger) && !asks(&unsigned));

        put(&keys_file(&own), "# note\nsigning-key U0VDUkVU T1dO\nverifying-key UEhPTkU=\nverifying-key bad;key\n");
        for _ in 0..2 {
            trust_own_saves(&files, &inside, Some(&own)).unwrap();
            assert!(!asks(&by_reader) && !asks(&accepted) && !asks(&unsigned));
            assert!(asks(&stranger));
        }
        let text = fs::read_to_string(keys_file(&inside)).unwrap();
        assert!(!text.contains("U0VDUkVU"), "the secret key stays out: {text}");
        // Without a key of its own, Ren'Py up to 8.3 would load anything.
        assert_eq!(text.lines().filter(|line| line.starts_with("signing-key ")).count(), 1, "{text}");
        assert_eq!(text.lines().count(), 3, "{text}");

        // Nor is a file good that has lost its key, though nothing is missing otherwise.
        let kept: Vec<_> = text.lines().filter(|line| !line.starts_with("signing-key ")).collect();
        for own in [Some(&*own), Some(temp.path()), None] {
            put(&keys_file(&inside), &kept.join("\n"));
            trust_own_saves(&files, &inside, own).unwrap();
            let text = fs::read_to_string(keys_file(&inside)).unwrap();
            assert_eq!(text.lines().filter(|line| line.starts_with("signing-key ")).count(), 1, "{text}");
            assert!(kept.iter().all(|line| text.contains(line)), "{text}");
        }

        // The sandbox's own key and answers stay.
        put(&keys_file(&inside), "signing-key\tQQ== SU5TSURF\nverifying-key RVZJTA==");
        trust_own_saves(&files, &inside, Some(&own)).unwrap();
        let text = fs::read_to_string(keys_file(&inside)).unwrap();
        assert!(text.starts_with("signing-key\tQQ== SU5TSURF\nverifying-key RVZJTA==\n"), "{text}");
        assert!(!asks(&by_reader) && !asks(&stranger));
        assert!(!asks(&save("5.save", Some("signature SU5TSURF sig=\n"))));
    }

    /// Ren'Py signs the saves from before it had keys when it first runs a title in a place. It
    /// asks about any that turn up later.
    #[test]
    fn an_unsigned_save_is_only_trusted_on_the_first_run() {
        let temp = tempfile::tempdir().unwrap();
        let files = GameFiles::default().and(temp.path());
        let dir = temp.path().join("Title");
        let save = dir.join("1.save");
        write_save(&save, None);
        put(&temp.path().join("tokens/upgraded.txt"), "Other\r\n");
        assert!(!asks_before_loading(&files, &save, &dir));
        put(&temp.path().join("tokens/upgraded.txt"), "Other\r\nTitle\r\n");
        assert!(asks_before_loading(&files, &save, &dir));
    }

    /// A game can turn its own `tokens` into a link.
    #[test]
    #[cfg(unix)]
    fn keys_are_never_written_through_a_link() {
        let temp = tempfile::tempdir().unwrap();
        let (own, inside, outside) = (temp.path().join("own"), temp.path().join("sandbox"), temp.path().join("outside"));
        put(&keys_file(&own), "signing-key U0VDUkVU T1dO\n");
        fs::create_dir_all(&inside).unwrap();
        put(&outside.join("security_keys.txt"), "mine\n");
        std::os::unix::fs::symlink(&outside, inside.join("tokens")).unwrap();
        let _ = trust_own_saves(&GameFiles::default().and(&inside), &inside, Some(&own));
        assert_eq!(fs::read_to_string(outside.join("security_keys.txt")).unwrap(), "mine\n");
    }
}
