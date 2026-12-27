//! Compare only equal-length gallery files. A hash narrows candidates, never proves equality.
#![allow(clippy::disallowed_methods, reason = "works in VNCove’s own data folder, which no contained game can write to")]

use std::collections::{hash_map::DefaultHasher, HashMap};
use std::fs::File;
use std::hash::Hasher;
use std::io::{self, Read};
use std::path::Path;

fn fingerprint(path: &str) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let mut hash = DefaultHasher::new();
    let mut buf = [0; 32768];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finish());
        }
        hash.write(&buf[..n]);
    }
}

fn equal(a: &str, b: &str) -> io::Result<bool> {
    let (mut a, mut b) = (File::open(a)?, File::open(b)?);
    let (mut x, mut y) = ([0; 32768], [0; 32768]);
    loop {
        let n = a.read(&mut x)?;
        if n == 0 {
            return Ok(b.read(&mut y)? == 0);
        }
        b.read_exact(&mut y[..n])?;
        if x[..n] != y[..n] {
            return Ok(false);
        }
    }
}

pub fn find(root: &Path, paths: Vec<String>) -> Vec<Vec<String>> {
    let Ok(root) = root.canonicalize() else {
        return vec![];
    };
    let mut sizes = HashMap::<u64, Vec<String>>::new();
    for path in paths {
        let Ok(file) = Path::new(&path).canonicalize() else {
            continue;
        };
        if !file.starts_with(&root) {
            continue;
        }
        if let Ok(meta) = file.metadata() {
            if meta.is_file() && meta.len() > 0 {
                sizes.entry(meta.len()).or_default().push(path);
            }
        }
    }
    let mut groups = vec![];
    for files in sizes.into_values().filter(|v| v.len() > 1) {
        let mut candidates = HashMap::<u64, Vec<Vec<String>>>::new();
        for path in files {
            let Ok(hash) = fingerprint(&path) else {
                continue;
            };
            let bucket = candidates.entry(hash).or_default();
            if let Some(group) = bucket
                .iter_mut()
                .find(|g| equal(&g[0], &path).unwrap_or(false))
            {
                group.push(path);
            } else {
                bucket.push(vec![path]);
            }
        }
        groups.extend(candidates.into_values().flatten().filter(|v| v.len() > 1));
    }
    groups
}

#[cfg(test)]
mod tests {
    #[test]
    fn verifies_bytes_and_respects_gallery_root() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("gallery");
        std::fs::create_dir(&root).unwrap();
        let mut paths = vec![];
        for (name, bytes) in [
            ("a", "abc"),
            ("b", "abc"),
            ("c", "xyz"),
            ("../outside", "abc"),
        ] {
            let path = root.join(name);
            std::fs::write(&path, bytes).unwrap();
            paths.push(path.to_string_lossy().into_owned());
        }
        assert_eq!(super::find(&root, paths.clone()), vec![paths[..2].to_vec()]);
    }
}
