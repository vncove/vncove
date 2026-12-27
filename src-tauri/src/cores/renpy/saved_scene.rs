//! Read only the newest slot's current master layer. Rollback history, store
//! variables and earlier slots do not establish who is on screen now.
use super::{pickle, saves::own_save_dirs};
use crate::{cores::SaveCtx, game_files::GameFiles};
use std::{collections::HashMap, io::Read, path::Path};

pub(super) fn latest(ctx: &SaveCtx<'_>) -> HashMap<String, Vec<String>> {
    let (files, dirs) = own_save_dirs(ctx);
    let slot = dirs
        .iter()
        .flat_map(|dir| files.items(dir))
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "save" || !entry.is_file() {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, path))
        })
        .max();
    slot.and_then(|(_, path)| read(&files, &path)).unwrap_or_default()
}

fn read(files: &GameFiles, path: &Path) -> Option<HashMap<String, Vec<String>>> {
    let root = read_log(files, path)?;
    scene(&root)
}

pub(super) fn read_log(files: &GameFiles, path: &Path) -> Option<pickle::Value> {
    const LIMIT: u64 = 16 * 1024 * 1024;
    let mut zip = zip::ZipArchive::new(files.open(path).ok()?).ok()?;
    let file = zip.by_name("log").ok()?;
    if file.size() > LIMIT {
        return None;
    }
    let mut data = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut data).ok()?;
    if data.len() as u64 > LIMIT {
        return None;
    }
    pickle::loads(&data).ok()
}

fn scene(root: &pickle::Value) -> Option<HashMap<String, Vec<String>>> {
    let current = root.items().get(1)?.attr("current")?;
    let master = current
        .attr("context")?
        .attr("scene_lists")?
        .attr("layers")?
        .get("master")?;
    let mut result = HashMap::new();
    for entry in master.items() {
        let Some(name) = entry.attr("name") else {
            continue;
        };
        let Some(parts) = name
            .items()
            .iter()
            .map(|part| part.as_str().map(str::to_lowercase))
            .collect::<Option<Vec<_>>>()
        else {
            continue;
        };
        if let Some((tag, attrs)) = parts.split_first() {
            if !attrs.is_empty()
                && entry
                    .attr("tag")
                    .and_then(|v| v.as_str().map(str::to_lowercase))
                    .as_ref()
                    == Some(tag)
            {
                result.insert(tag.clone(), attrs.to_vec());
            }
        }
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;
    use std::io::Write;

    #[test]
    fn reads_current_master_only_and_ignores_invalid_slots() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("1.save");
        fs::write(&path, b"invalid").unwrap();
        assert!(read(&GameFiles::default().and(tmp.path()), &path).is_none());
        // Protocol 2 inert objects with the same attributes as the save log.
        let object = |key: &str, value: &str| format!("ctest\nNode\n)R}}V{key}\n{value}sb");
        let actor = "ctest\nEntry\n)R}Vtag\nVdoc\nsVname\n(Vdoc\nVsmile\ntsb";
        let master = format!("}}Vmaster\n]{actor}as");
        let mut value = object("layers", &master);
        for name in ["scene_lists", "context", "current"] {
            value = object(name, &value);
        }
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        zip.start_file("log", zip::write::SimpleFileOptions::default())
            .unwrap();
        write!(zip, "(}}{value}t.").unwrap();
        zip.finish().unwrap();
        assert_eq!(read(&GameFiles::default().and(tmp.path()), &path).unwrap()["doc"], ["smile"]);
    }
}
