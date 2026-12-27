use super::progress::is_portable;
use super::storage::*;
use super::*;
use crate::db::Game;
use std::collections::HashSet;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaveMigrationSummary {
    pub saves_copied: usize,
    pub backups_copied: usize,
    pub persistent_carried_over: bool,
    pub conflicts_skipped: usize,
}

/// The keys that Ren'Py signs saves with, in the `tokens` folder beside its save folders. They say
/// whose saves a game trusts, so one game never gets another's.
fn is_ren_py_key(relative: &Path) -> bool {
    let parts: Vec<_> = relative.iter().map(|part| part.to_string_lossy().to_ascii_lowercase()).collect();
    parts.windows(2).any(|pair| matches!(pair[0].as_str(), "renpy" | ".renpy") && pair[1] == "tokens")
}

impl SaveMigrationSummary {
    fn copy(
        &mut self,
        files: &GameFiles,
        source: &Path,
        target: &Path,
        backup: bool,
        slot: bool,
    ) -> Result<(), String> {
        if source == target {
            return Ok(());
        }
        if files.exists(target) || !copy_new(files, source, target)? {
            if !same_file_contents(files, source, target)? {
                self.conflicts_skipped += 1;
            }
        } else if backup {
            self.backups_copied += 1;
        } else if slot {
            self.saves_copied += 1;
            self.persistent_carried_over |= file_name(source)?.starts_with("persistent");
        }
        Ok(())
    }
}

pub fn copy_saves_between_games(
    app_data: &Path,
    source_game: &Game,
    target_game: &Game,
) -> Result<SaveMigrationSummary, String> {
    if source_game.id == target_game.id || source_game.engine != target_game.engine {
        return Err("Choose different titles that use the same game engine.".into());
    }
    let mut summary = SaveMigrationSummary::default();
    let mut visited = HashSet::new();
    let (target, source) = (places(target_game, app_data), places(source_game, app_data));
    let files = source.files.clone().and_all(target.files);
    let core = crate::cores::get_by_str(&source_game.engine);
    let source_root = sandbox::sandbox_root(app_data, &source_game.id);
    let target_root = sandbox::sandbox_root(app_data, &target_game.id);
    // Preserve the sandbox's relative layout, remapping the primary directory when
    // the full release changed its save identity.
    if source_game.sandboxed
        && target_game.sandboxed
        && files.is_dir(&source_root)
    {
        for entry in files.walk(&source_root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().is_file() {
                continue;
            }
            let src = entry.path();
            let name = file_name(src)?;
            let relative = src.strip_prefix(&source_root).map_err(|e| e.to_string())?;
            if is_ren_py_key(relative) {
                continue;
            }
            let rel = match (source.dirs.first(), target.dirs.first()) {
                (Some(old), Some(new))
                    if src.parent() == Some(old) && new.starts_with(&target_root) =>
                {
                    new.strip_prefix(&target_root)
                        .map_err(|e| e.to_string())?
                        .join(name)
                }
                _ => relative.to_owned(),
            };
            let dest = target_root.join(rel);
            summary.copy(&files, src, &dest, false, is_portable(core, name))?;
            visited.insert(src.to_owned());
        }
    }
    for (folder, backup) in [("backups", true), ("save_thumbs", false)] {
        let src = app_data.join(folder).join(&source_game.id);
        let dst = app_data.join(folder).join(&target_game.id);
        let files = GameFiles::default().and(&src).and(&dst);
        for item in files.items(&src).into_iter().filter(|item| item.is_file()) {
            let source = item.path();
            let name = file_name(&source)?;
            // A copied backup must never restore into the demo's original folder.
            let dest_name = if backup && name.starts_with("local-") {
                name.replacen("local-", "demo-", 1)
            } else {
                name.to_owned()
            };
            // Only where it belongs in either title goes along.
            let origin = backup_origin(&source).filter(|origin| backup && (origin.place.is_some() || origin.name.is_some()));
            let target = dst.join(dest_name);
            if let Some(origin) = origin.filter(|_| !files.exists(&target)) {
                note_origin(&files, &target, &Origin { folder: None, ..origin })?;
            }
            summary.copy(&files, &source, &target, backup, false)?;
        }
    }
    if let Some(target) = target.dirs.first() {
        for dir in &source.dirs {
            for save in source.saves_in(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
                let src = dir.join(&save);
                if !visited.contains(&src) && is_portable(core, file_name(&save)?) {
                    summary.copy(&files, &src, &target.join(save), false, true)?;
                }
            }
        }
    }
    Ok(summary)
}
