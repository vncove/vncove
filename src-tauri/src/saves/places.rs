//! Where a title keeps its saves. Everything that lists, copies, moves or deletes saves asks here,
//! so that no two parts of VNCove can disagree about which files are the reader's.
use super::storage::{backed_up_name, backup_origin, file_name, is_name_here, keep_backup, Origin};
use super::*;
use crate::cores::{EngineCore, SaveCtx};
use crate::db::Game;
use std::io;

/// A title's save folders, its main one first, and the only way to the files in them.
pub struct Places {
    pub files: GameFiles,
    pub dirs: Vec<PathBuf>,
    pub(super) title: PathBuf,
    sandbox: Option<PathBuf>,
    core: &'static dyn EngineCore,
}

/// Where a title keeps its saves, and the folders VNCove may touch to work with them.
pub fn places(game: &Game, app_data: &Path) -> Places {
    let ctx = SaveCtx::of(game, app_data);
    let core = crate::cores::get_by_str(&game.engine);
    let dirs = core.save_dirs(&ctx);
    Places::new(core, &ctx, dirs)
}

impl Places {
    pub(super) fn new(core: &'static dyn EngineCore, ctx: &SaveCtx<'_>, dirs: Vec<PathBuf>) -> Self {
        let sandbox = ctx.app_data.filter(|_| ctx.sandboxed).map(|ad| sandbox::sandbox_root(ad, ctx.game_id));
        let title = crate::game_files::title_folder(ctx.game_path);
        Self { files: ctx.files_with(&dirs), dirs, title, sandbox, core }
    }

    /// Any folders at all, for a test.
    #[cfg(test)]
    pub fn at(engine: &str, files: GameFiles, dirs: Vec<PathBuf>) -> Self {
        Self { files, dirs, title: PathBuf::new(), sandbox: None, core: crate::cores::get_by_str(engine) }
    }

    /// Every file in a save folder, by its path from there. A folder that isn't there has none, but
    /// one that can't be read is an error, so that it isn't taken for a title without saves.
    ///
    /// Some engines save beside the game itself. There, only what the engine names like a save counts.
    pub fn files_in(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let beside_the_game = dir == self.title;
        let ours = |entry: &DirEntry| {
            let name = entry.file_name().to_string_lossy();
            if beside_the_game {
                entry.file_type().is_file() && self.core.is_save_beside_game(&name)
            } else if entry.file_type().is_dir() {
                !(entry.depth() == 1 && self.core.makes_folder_again(&name)) && !self.dirs.iter().any(|dir| dir == entry.path())
            } else {
                !is_clutter(&name)
            }
        };
        find_saves(&self.files, dir, ours)
    }

    /// The files in a save folder that hold something of the reader's.
    pub fn saves_in(&self, dir: &Path) -> io::Result<Vec<PathBuf>> {
        let mut found = self.files_in(dir)?;
        found.retain(|save| save.file_name().is_some_and(|name| self.core.holds_progress(&name.to_string_lossy())));
        Ok(found)
    }

    /// Every save of the title.
    pub fn all(&self) -> Result<Vec<PathBuf>, String> {
        let mut found = Vec::new();
        for dir in &self.dirs {
            let saves = self.saves_in(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            found.extend(saves.into_iter().map(|save| dir.join(save)));
        }
        Ok(found)
    }

    /// The save folder that `path` belongs in, and its way there from it. The file needn't exist.
    pub fn place_of(&self, path: &Path) -> Option<(&Path, PathBuf)> {
        let within = |dir: &Path| {
            let inner = path.strip_prefix(dir).ok().map(Path::to_path_buf);
            inner.or_else(|| Some(path.strip_prefix(self.files.real(dir).ok()?).ok()?.to_path_buf()))
        };
        let name = file_name(path).ok()?;
        let (dir, inner) = self
            .dirs
            .iter()
            .filter_map(|dir| Some((dir.as_path(), within(dir)?)))
            .min_by_key(|(_, inner)| inner.components().count())?;
        let plain = inner.components().all(|part| matches!(part, std::path::Component::Normal(_)));
        let beside_the_game = dir == self.title;
        let fits = !beside_the_game || (inner.components().count() == 1 && self.core.is_save_beside_game(name));
        (plain && fits).then_some((dir, inner))
    }

    /// Where a save of this title belongs, for its backup to remember.
    pub(super) fn place(&self, save: &Path) -> Option<Place> {
        let Some((dir, inner)) = self.place_of(save) else {
            let below = |folder: &Path| way(save.strip_prefix(folder).ok()?.parent()?);
            let in_sandbox = self.sandbox.as_ref().and_then(|sandbox| below(sandbox)).map(Place::Sandbox);
            return in_sandbox.or_else(|| below(&self.title).map(Place::Left));
        };
        let folder = inner.parent()?;
        if !dir.starts_with(&self.title) {
            way(folder).map(Place::Home)
        } else if self.first(true).is_some_and(|main| main == dir) {
            way(folder).map(Place::Game)
        } else {
            way(&dir.strip_prefix(&self.title).ok()?.join(folder)).map(Place::Title)
        }
    }

    /// The folder that a remembered place is now, for a save of this name.
    pub(super) fn find(&self, place: &Place, name: &str) -> Option<PathBuf> {
        let (from, way) = match place {
            Place::Home(way) => (self.first(false)?, way),
            Place::Game(way) => (self.first(true)?, way),
            Place::Title(way) | Place::Left(way) => (&self.title, way),
            Place::Sandbox(way) => (self.sandbox.as_ref()?, way),
        };
        let folder = way.split('/').filter(|part| !part.is_empty()).fold(from.clone(), |folder, part| folder.join(part));
        let known = matches!(place, Place::Sandbox(_) | Place::Left(_)) || self.place_of(&folder.join(name)).is_some();
        (place.is_plain() && known).then_some(folder)
    }

    /// The file that a backup is a copy of. Fails if that isn't certain, since a restore replaces it.
    pub(super) fn origin_of(&self, backup: &Path) -> Result<PathBuf, String> {
        const GONE: &str = "The original save folder is no longer available for this title. No saves were changed.";
        let name = &backed_up_name(backup)?;
        let main = || self.dirs.first().cloned().ok_or("No known save folder for this title.");
        let origin = backup_origin(backup).filter(|origin| origin.folder.is_some() || origin.place.is_some());
        let is_left = matches!(origin, Some(Origin { place: Some(Place::Left(_)), .. }));
        let folder = if let Some(origin) = origin {
            let there = origin.folder.and_then(|folder| {
                let (dir, inner) = self.place_of(&folder.join(name))?;
                Some(dir.join(inner.parent()?))
            });
            match there.or_else(|| self.find(origin.place.as_ref()?, name)) {
                Some(folder) => folder,
                // In any of its folders, the engine takes the save for the same slot.
                None if origin.place.as_ref().is_some_and(Place::is_plain) && !is_left && self.core.mirrors_saves() => main()?,
                None => return Err(GONE.into()),
            }
        } else if file_name(backup)?.starts_with("local-") {
            return Err("Cannot verify this backup’s original save folder.".into());
        } else if self.core.mirrors_saves() {
            main()?
        } else {
            // From before backups remembered their folder.
            let mut same_name = self.all()?;
            same_name.retain(|save| save.file_name().is_some_and(|found| found == name.as_str()));
            match same_name.as_slice() {
                [] => main()?,
                [save] => save.parent().ok_or(GONE)?.to_path_buf(),
                _ => return Err(format!("This title has several saves called {name}, and the backup doesn’t say which one it is. No saves were changed.")),
            }
        };
        let save = folder.join(name);
        let known = is_left || self.place_of(&save).is_some() || self.sandbox.as_ref().is_some_and(|sandbox| save.starts_with(sandbox));
        if known { Ok(save) } else { Err(GONE.into()) }
    }

    /// Add one of the title's saves to its backups.
    pub fn back_up(&self, save: &Path, backups: &Path) -> Result<PathBuf, String> {
        let folder = save.parent().ok_or("Save folder missing")?;
        let folder = self.files.real(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        keep_backup(&self.files, save, &Origin { folder: Some(folder), place: self.place(save), name: None }, backups)
    }

    /// The first save folder inside the title's own folder, or the first one outside it.
    pub(super) fn first(&self, in_title: bool) -> Option<&PathBuf> {
        self.dirs.iter().find(|dir| dir.starts_with(&self.title) == in_title)
    }
}

/// The folder a save belongs in, by its way there from a place that the title also has in another
/// install, with or without its sandbox, and on another computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// From the folder its engine gave it, outside the game.
    Home(String),
    /// From the folder inside the game that it saves in first.
    Game(String),
    /// From the game's own folder.
    Title(String),
    /// From the sandbox, for saves in a folder that VNCove doesn't know.
    Sandbox(String),
    /// From the game's own folder too, for a file that an update found in the old version, and that
    /// may or may not be a save.
    Left(String),
}

impl Place {
    /// It may come from someone else's archive, so it must not lead anywhere but inwards.
    pub(super) fn is_plain(&self) -> bool {
        let (Self::Home(way) | Self::Game(way) | Self::Title(way) | Self::Sandbox(way) | Self::Left(way)) = self;
        way.is_empty() || way.split('/').all(is_name_here)
    }
}

/// A folder in a form that reads the same on every system.
pub(super) fn way(folder: &Path) -> Option<String> {
    let parts: Option<Vec<_>> = folder.iter().map(|part| part.to_str()).collect();
    Some(parts?.join("/"))
}

/// Written by file managers, never read by a game.
pub(crate) fn is_clutter(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

/// The files under `dir`, by their path from there.
pub(super) fn find_saves(files: &GameFiles, dir: &Path, wanted: impl Fn(&DirEntry) -> bool) -> io::Result<Vec<PathBuf>> {
    match files.metadata(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        found => {
            if !found?.is_dir() {
                return Ok(vec![]);
            }
        }
    }
    let mut found = Vec::new();
    for entry in files.walk(dir)?.into_iter().filter_entry(|entry| entry.depth() == 0 || wanted(entry)) {
        let entry = entry?;
        if entry.file_type().is_file() {
            found.extend(entry.path().strip_prefix(dir).map(Path::to_path_buf));
        }
    }
    Ok(found)
}

/// The slots of an engine whose save files say nothing about themselves. One in a folder of its
/// own, such as a profile, is named by its way there.
pub fn list_plain_slots(core: &'static dyn EngineCore, ctx: &SaveCtx<'_>, kind: &str) -> Vec<SaveSlot> {
    let places = Places::new(core, ctx, core.save_dirs(ctx));
    let mut slots = Vec::new();
    for dir in &places.dirs {
        for inner in places.saves_in(dir).unwrap_or_default() {
            let path = dir.join(&inner);
            let Some(meta) = file_name(&path).ok().filter(|name| core.is_slot_file(name)).and_then(|_| places.files.metadata(&path).ok())
            else {
                continue;
            };
            let name = inner.to_string_lossy().replace('\\', "/");
            slots.push(SaveSlot {
                id: format!("s:{}", path.display()),
                game_id: ctx.game_id.to_string(),
                slot_name: name.clone(),
                file_path: path.to_string_lossy().into_owned(),
                screenshot: None,
                timestamp: mtime_to_rfc3339(meta.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH)),
                is_backup: false,
                display_name: Some(name),
                kind: kind.into(),
                size_bytes: meta.len(),
                play_time_secs: None,
                load_slot_id: None,
                save_dir: Some(dir.to_string_lossy().into_owned()),
                page_name: None,
            });
        }
    }
    slots.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    slots
}
