use super::places::way;
use super::progress::is_portable;
use super::storage::*;
use super::*;
use crate::cores::{EngineCore, SaveCtx};
use crate::db::Game;
use crate::downloads::Staging;
use std::collections::{HashMap, HashSet};
use std::fs;

/// The most that an update adds to a title's backups by itself.
const MOST_LEFT: usize = 1000;
/// Up to this many bytes, two files can be the same by chance, and neither tells whose it is.
const MARKER: u64 = 64;
const MOST_LEFT_BYTES: u64 = 1_000_000_000;

#[allow(clippy::disallowed_methods, reason = "for VNCove’s own data and verified installs; a link is removed, not followed")]
fn remove_if_present(path: &Path) -> Result<(), String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.to_string()),
    };
    if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(|e| format!("Failed to remove {}: {e}", path.display()))
}

pub fn purge_app_data_for_game(
    app_data: &Path,
    game_id: &str,
    _cover_image: Option<&str>,
) -> Result<(), String> {
    for path in [game_backup_dir(app_data, game_id), app_data.join("save_thumbs").join(game_id)] {
        remove_if_present(&path)?;
    }
    remove_covers(app_data, game_id)
}

/// Delete the covers that VNCove saved for a title. A cover the reader chose is a file of theirs.
pub fn remove_covers(app_data: &Path, game_id: &str) -> Result<(), String> {
    let covers = GameFiles::default().and(&app_data.join("covers"));
    for cover in covers.list(&app_data.join("covers")).unwrap_or_default() {
        let name = cover.name();
        let rest = name.strip_prefix(game_id);
        if cover.is_file() && rest.is_some_and(|rest| rest.starts_with(['.', '-'])) {
            remove_if_present(&cover.path())?;
        }
    }
    Ok(())
}

/// The caller checks recorded ownership and other library entries before cleanup.
/// A library root, any of its ancestors, and application state are never installs.
#[allow(clippy::disallowed_methods, reason = "decides where an install really is, links included")]
pub fn validate_managed_install(
    game_path: &Path,
    library_path: Option<&Path>,
    app_data: &Path,
) -> Result<(), String> {
    if !game_path.try_exists().map_err(|e| e.to_string())? {
        return Ok(());
    }
    let path = game_path.canonicalize().map_err(|e| e.to_string())?;
    let default = app_data.join("library");
    let roots: Vec<_> = library_path
        .into_iter()
        .chain([default.as_path()])
        .filter_map(|r| r.canonicalize().ok())
        .collect();
    if !roots.iter().any(|r| path.starts_with(r))
        || roots.iter().any(|r| r.starts_with(&path))
        || app_data
            .canonicalize()
            .is_ok_and(|ad| ad.starts_with(&path))
        || game_path.is_symlink()
    {
        return Err(format!(
            "Refusing to delete an unverified install: {}",
            game_path.display()
        ));
    }
    Ok(())
}

#[allow(clippy::disallowed_methods, reason = "works from real paths inside a library")]
pub fn remove_managed_install(
    game_path: &Path,
    library_path: Option<&Path>,
    app_data: &Path,
) -> Result<(), String> {
    validate_managed_install(game_path, library_path, app_data)?;
    remove_if_present(game_path)?;
    // ZIP installs extract into a wrapper folder. Drop it only when it is now empty and
    // still strictly inside a library root, so no other files or roots are touched.
    if let Some(parent) = game_path.parent() {
        let default = app_data.join("library");
        let roots: Vec<_> = library_path
            .into_iter()
            .chain([default.as_path()])
            .filter_map(|r| r.canonicalize().ok())
            .collect();
        if let Ok(parent) = parent.canonicalize() {
            let inside = roots.iter().any(|r| parent.starts_with(r) && parent != *r);
            if inside && fs::read_dir(&parent).is_ok_and(|mut d| d.next().is_none()) {
                let _ = fs::remove_dir(&parent);
            }
        }
    }
    Ok(())
}

/// The Ren'Py save folder on this computer that a title names as its own. A sandboxed title has
/// none: it can't reach that folder, and could name another title's.
pub(super) fn verified_host_dir(game: &Game, home: &Path) -> Option<PathBuf> {
    if game.engine != "renpy" || game.sandboxed {
        return None;
    }
    let configured = crate::cores::renpy::discover_save_directory(Path::new(&game.path))?;
    if configured.eq_ignore_ascii_case("tokens") {
        return None;
    }
    let root = home.join(if cfg!(target_os = "macos") {
        "Library/RenPy"
    } else {
        ".renpy"
    });
    let dir = root.join(configured);
    GameFiles::default().and(&root).check(&dir).is_ok().then_some(dir)
}

/// Preflight every folder before deleting a slot. Never delete a whole host folder,
/// or infer ownership from the name of the install alone.
pub fn purge_live_saves(game: &Game, app_data: &Path, all_games: &[Game]) -> Result<(), String> {
    let host = crate::sandbox::reader_folder("HOME").and_then(|home| verified_host_dir(game, &home));
    purge_candidates(game, app_data, all_games, host, places(game, app_data).dirs)
}

pub(super) fn purge_candidates(
    game: &Game,
    app_data: &Path,
    all_games: &[Game],
    host: Option<PathBuf>,
    dirs: Vec<PathBuf>,
) -> Result<(), String> {
    let mut files = SaveCtx::of(game, app_data).own_files();
    if let Some(host) = &host {
        files = files.and(host);
    }
    // A folder elsewhere, or behind a link, is left alone.
    let dirs: Vec<_> = dirs.into_iter().filter(|dir| files.is_dir(dir)).collect();
    let candidates: Vec<_> = dirs.iter().filter_map(|dir| files.real(dir).ok()).collect();
    if candidates.is_empty() {
        return Ok(());
    }
    // A sandboxed title may still have saves from before outside its sandbox.
    let others = all_games.iter().filter(|other| other.id != game.id);
    for other in others.flat_map(|other| [true, false].map(|sandboxed| Game { sandboxed, ..other.clone() })) {
        let theirs = places(&other, app_data);
        for shared in theirs.dirs.iter().filter_map(|dir| theirs.files.real(dir).ok()) {
            if candidates.contains(&shared) {
                return Err(format!(
                    "{} also uses {}. Remove only the library entry to keep shared saves.",
                    other.title,
                    shared.display()
                ));
            }
        }
    }
    let core = crate::cores::get_by_str(&game.engine);
    let mut own = Places::new(core, &SaveCtx::of(game, app_data), dirs);
    own.files = files;
    for dir in &own.dirs {
        let slots = own.saves_in(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut folders: Vec<_> = slots.iter().filter_map(|slot| Some(dir.join(slot).parent()?.to_path_buf())).collect();
        for slot in slots.iter().map(|slot| dir.join(slot)).filter(|slot| file_name(slot).is_ok_and(|name| is_portable(core, name))) {
            own.files.remove_file(&slot).map_err(|e| format!("{}: {e}", slot.display()))?;
        }
        // Only remove empty folders. Auxiliary files may belong to a different user or title.
        folders.push(dir.clone());
        folders.sort_by_key(|folder| std::cmp::Reverse(folder.components().count()));
        for folder in folders {
            let _ = own.files.remove_empty_dir(&folder);
        }
    }
    Ok(())
}

/// The save folders inside one build of a title.
fn in_build(core: &'static dyn EngineCore, path: &Path, ad: &Path, game_id: &str) -> Places {
    let ctx = SaveCtx { game_id, game_path: path, sandboxed: true, app_data: Some(ad) };
    let mut dirs = core.save_dirs(&ctx);
    dirs.retain(|dir| dir.starts_with(path));
    Places::new(core, &ctx, dirs)
}

/// The folder in a new build for the saves that were in `src` in the old one.
fn counterpart(old: &Places, new: &Places, src: &Path) -> Option<PathBuf> {
    let main = new.first(true)?;
    let inner = src.strip_prefix(&old.title).ok()?;
    if old.first(true).is_some_and(|main| main == src) || inner.as_os_str().is_empty() {
        return Some(main.clone());
    }
    let same = new.title.join(inner);
    // A Mac app often has the version in its name.
    let app = inner.ancestors().find(|part| part.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("app")));
    let moved = app.is_some_and(|app| !new.files.is_dir(&new.title.join(app)));
    Some(if moved && !new.dirs.contains(&same) { main.clone() } else { same })
}

/// Take the saves inside a title along to a build that VNCove has just unpacked.
pub fn carry_install_saves(old_path: &Path, new_root: &Path, engine: &Engine, ad: &Path, game_id: &str) -> Result<usize, String> {
    carry_saves(old_path, new_root, engine, ad, game_id, true)
}

/// Take the saves inside a title along to its new build, with their dates. Where both have a save,
/// one version stays and both become backups: the reader's stays in a build that is `just_unpacked`,
/// since the other can only be the developer's. The reader may have played any other build there,
/// so the newer one stays.
pub fn carry_saves(
    old_path: &Path,
    new_root: &Path,
    engine: &Engine,
    ad: &Path,
    game_id: &str,
    just_unpacked: bool,
) -> Result<usize, String> {
    let backups = game_backup_dir(ad, game_id);
    let core = crate::cores::get(engine.clone());
    let (old, new) = (in_build(core, old_path, ad, game_id), in_build(core, new_root, ad, game_id));
    let files = old.files.clone().and_all(new.files.clone()).and(&backups);
    if old_path == new_root {
        return Ok(0);
    }
    let date = |path: &Path| files.metadata(path).and_then(|meta| meta.modified()).map_err(|e| format!("{}: {e}", path.display()));
    if just_unpacked {
        // Engines that keep several copies of a slot open the newest, and so does Continue.
        // If the old build is gone, only the new one can still name the reader's folders outside it.
        let mut oldest = None;
        for (game_path, sandboxed) in [(old_path, true), (old_path, false), (new_root, true), (new_root, false)] {
            let ctx = SaveCtx { game_id, game_path, sandboxed, app_data: Some(ad) };
            let mut dirs = core.save_dirs(&ctx);
            dirs.retain(|dir| !dir.starts_with(new_root));
            let readers = Places::new(core, &ctx, dirs);
            let saves = readers.dirs.iter().flat_map(|dir| readers.saves_in(dir).unwrap_or_default().into_iter().map(|save| dir.join(save)));
            let dates = saves.filter_map(|save| readers.files.metadata(&save).ok()?.modified().ok());
            oldest = oldest.into_iter().chain(dates).min();
        }
        let before = oldest.and_then(|date| date.checked_sub(std::time::Duration::from_secs(60)));
        for shipped in new.all()? {
            if let Some(before) = before.filter(|_| oldest < date(&shipped).ok()) {
                files.date(&shipped, before).map_err(|e| format!("{}: {e}", shipped.display()))?;
            }
        }
    }
    if !files.exists(old_path) {
        return Ok(0);
    }
    // A backup of either version goes back to where the save is in the new build.
    let keep = |save: &Path, belongs: &Path| -> Result<(), String> {
        let folder = belongs.parent().and_then(|folder| files.real(folder).ok());
        let backup = keep_backup(&files, save, &Origin { folder, place: new.place(belongs), name: None }, &backups)?;
        files.date(&backup, date(save)?).map_err(|e| format!("{}: {e}", backup.display()))
    };
    let mut carried = HashSet::new();
    let mut count = 0;
    for src in &old.dirs {
        files.check_save_folder(src)?;
        let saves = old.files_in(src).map_err(|e| format!("{}: {e}", src.display()))?;
        if saves.is_empty() {
            continue;
        }
        let dst = counterpart(&old, &new, src).ok_or("Cannot determine the new release’s save folder.")?;
        files.check_save_folder(&dst)?;
        for save in saves {
            let (from, to) = (src.join(&save), dst.join(&save));
            let there = files.exists(&to);
            if there && !same_file_contents(&files, &from, &to)? {
                keep(&from, &to)?;
                // The folder the title used first comes first.
                if carried.contains(&to) {
                    continue;
                }
                keep(&to, &to)?;
                if !just_unpacked && date(&to)? > date(&from)? {
                    continue;
                }
            }
            copy_over(&files, &from, &to)?;
            carried.insert(to);
            count += usize::from(!there);
        }
    }
    Ok(count)
}

/// Make sure that `carry_saves` left nothing out: every file in the old save folders is in the new
/// ones or a backup. Reads all of them again.
pub fn check_carried(old_path: &Path, new_root: &Path, engine: &Engine, ad: &Path, game_id: &str) -> Result<(), String> {
    let backups = game_backup_dir(ad, game_id);
    let core = crate::cores::get(engine.clone());
    let (old, new) = (in_build(core, old_path, ad, game_id), in_build(core, new_root, ad, game_id));
    let files = old.files.clone().and_all(new.files.clone()).and(&backups);
    let kept: Vec<_> = list_saves(&backups).into_iter().map(|backup| PathBuf::from(backup.path)).collect();
    for src in &old.dirs {
        let dst = counterpart(&old, &new, src).ok_or("Cannot determine the new release’s save folder.")?;
        for save in old.files_in(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let from = src.join(&save);
            let name = file_name(&from)?;
            let copies = kept.iter().filter(|backup| backed_up_name(backup).is_ok_and(|backup| backup == name));
            let mut found = false;
            for copy in std::iter::once(&dst.join(&save)).chain(copies).filter(|copy| files.is_file(copy)) {
                found = found || same_file_contents(&files, &from, copy)?;
            }
            if !found {
                return Err(format!("“{}” didn’t arrive.", save.display()));
            }
        }
    }
    Ok(())
}

/// Links in the save folders of a build. Nothing follows them, so `carry_saves` leaves them out.
pub fn linked_saves(build: &Path, engine: &Engine, ad: &Path, game_id: &str) -> Result<Vec<PathBuf>, String> {
    let places = in_build(crate::cores::get(engine.clone()), build, ad, game_id);
    let mut links = Vec::new();
    for dir in places.dirs.iter().filter(|dir| places.files.is_dir(dir)) {
        for entry in places.files.walk(dir).map_err(|e| format!("{}: {e}", dir.display()))?.into_iter().flatten() {
            if entry.path_is_symlink() && !links.iter().any(|link| link == entry.path()) {
                links.push(entry.into_path());
            }
        }
    }
    Ok(links)
}

/// What `carry_saves` is about to replace in a build, to put it back if the build isn't used after all.
pub struct Before {
    files: GameFiles,
    /// The save that is brought, where it goes, and a copy of what was there.
    saves: Vec<(PathBuf, PathBuf, Option<PathBuf>)>,
    /// Folders that weren't there, the innermost first.
    new_folders: Vec<PathBuf>,
    _copies: Staging,
}

impl Before {
    pub fn note(old_path: &Path, new_root: &Path, engine: &Engine, ad: &Path, game_id: &str) -> Result<Self, String> {
        let core = crate::cores::get(engine.clone());
        let (old, new) = (in_build(core, old_path, ad, game_id), in_build(core, new_root, ad, game_id));
        let copies = Staging::new(ad)?;
        let files = old.files.clone().and_all(new.files.clone()).and(copies.path());
        let (mut saves, mut new_folders) = (Vec::new(), Vec::new());
        for src in &old.dirs {
            let dst = counterpart(&old, &new, src).ok_or("Cannot determine the new release’s save folder.")?;
            for save in old.files_in(src).map_err(|e| format!("{}: {e}", src.display()))? {
                let to = dst.join(&save);
                let copy = files.is_file(&to).then(|| copies.path().join(saves.len().to_string()));
                if let Some(copy) = &copy {
                    copy_over(&files, &to, copy)?;
                }
                let above = to.ancestors().skip(1).take_while(|dir| *dir != new_root && !files.exists(dir));
                new_folders.extend(above.map(Path::to_path_buf));
                saves.push((src.join(save), to, copy));
            }
        }
        new_folders.sort_by_key(|dir| std::cmp::Reverse(dir.components().count()));
        new_folders.dedup();
        Ok(Self { files, saves, new_folders, _copies: copies })
    }

    /// Put everything back. Only what was brought is touched: a file that is something else by now
    /// isn't VNCove's.
    pub fn put_back(&self) -> Result<(), String> {
        let mut failed = Ok(());
        for (from, to, copy) in &self.saves {
            if !self.files.is_file(to) || !same_file_contents(&self.files, from, to).unwrap_or(false) {
                continue;
            }
            let done = match copy {
                Some(copy) => copy_over(&self.files, copy, to),
                None => self.files.remove_file(to).map_err(|e| format!("{}: {e}", to.display())),
            };
            failed = failed.and(done);
        }
        for dir in &self.new_folders {
            // One with something else in it stays.
            let _ = self.files.remove_empty_dir(dir);
        }
        failed
    }
}

/// The path in the new build for a file of the old one. A Mac app often has the version in its name.
fn new_name(name: &str, new: &Places) -> String {
    for (end, _) in name.match_indices(".app/") {
        let app = &name[..end + 4];
        let above = app.rsplit_once('/').map_or("", |(above, _)| above);
        if new.files.is_dir(&new.title.join(app)) {
            continue;
        }
        let there: Vec<_> = new.files.items(&new.title.join(above)).into_iter().map(|item| item.name()).filter(|item| item.ends_with(".app")).collect();
        if let [renamed] = there.as_slice() {
            let above = if above.is_empty() { String::new() } else { format!("{above}/") };
            return format!("{above}{renamed}{}", &name[end + 4..]);
        }
    }
    name.to_owned()
}

/// Delete the old copy of a title that has been updated, but only once nothing in it would be lost.
/// VNCove can't know every place a game saves in, or what the reader added. So each file whose
/// contents are neither in the new version nor in a backup becomes a backup first. Returns how many
/// those are. The error says why the old copy stays.
pub fn remove_replaced_install(
    old_path: &Path,
    new_root: &Path,
    engine: &Engine,
    library_path: Option<&Path>,
    ad: &Path,
    game_id: &str,
) -> Result<usize, String> {
    let backups = game_backup_dir(ad, game_id);
    let core = crate::cores::get(engine.clone());
    let (old, new) = (in_build(core, old_path, ad, game_id), in_build(core, new_root, ad, game_id));
    let files = old.files.clone().and_all(new.files.clone()).and(&backups);
    let kept: Vec<_> = list_saves(&backups).into_iter().map(|backup| PathBuf::from(backup.path)).collect();
    let mut kept_as: HashMap<String, Vec<&Path>> = HashMap::new();
    for backup in &kept {
        if let Ok(name) = backed_up_name(backup) {
            kept_as.entry(name).or_default().push(backup);
        }
    }
    // Whether the same bytes are at `there`, or in a backup of a file that was here or belongs there.
    // An empty file, or one that only says "1", is like many others, so where it was matters.
    let is_kept = |path: &Path, there: &Path| -> Result<bool, String> {
        let here = path.parent().and_then(|folder| files.real(folder).ok());
        let left = there.parent().and_then(|folder| way(folder.strip_prefix(new_root).ok()?)).map(Place::Left);
        let places = [new.place(there), left];
        let belongs = |origin: Origin| {
            origin.folder.is_some() && origin.folder == here || origin.place.is_some() && places.contains(&origin.place)
        };
        let copies = kept_as.get(file_name(path)?).into_iter().flatten().copied();
        let copies = copies.filter(|copy| backup_origin(copy).is_some_and(belongs));
        for copy in copies.chain([there]).filter(|copy| files.is_file(copy)) {
            if same_file_contents(&files, path, copy)? {
                return Ok(true);
            }
        }
        Ok(false)
    };
    let lost = |name: &str| format!("“{name}” in it isn’t in the new version or your backups.");
    let mut saves = HashSet::new();
    for src in &old.dirs {
        let dst = counterpart(&old, &new, src);
        for save in old.files_in(src).map_err(|e| format!("{}: {e}", src.display()))? {
            let path = src.join(&save);
            let there = dst.as_ref().map_or_else(|| path.clone(), |dst| dst.join(&save));
            if there == path || !is_kept(&path, &there)? {
                return Err(lost(&save.to_string_lossy()));
            }
            saves.insert(path);
        }
    }
    let now = crate::installs::files_now(ad, game_id, old_path)?;
    let names: Vec<_> = now.iter().map(|(name, _)| name.clone()).collect();
    let likely = super::likely::likely_saves(&names);
    let mut unknown = Vec::new();
    for (name, changed) in &now {
        let path = old_path.join(name);
        let is_likely = likely.contains(name.as_str());
        let makes_again = !is_likely && core.makes_file_again(name, &|other| files.is_file(&old_path.join(other)));
        let is_log = core.changes_while_playing(name) && !core.is_save_beside_game(name);
        if saves.contains(&path) || makes_again || is_log || name.rsplit('/').next().is_some_and(is_clutter) {
            continue;
        }
        let belongs = new_name(name, &new);
        let there = new_root.join(&belongs);
        // Where the new version has the same part of the game, it takes the place of the old one.
        if files.is_file(&there) && !changed && !is_likely {
            continue;
        }
        if !files.is_file(&path) {
            // A link that came with the game holds nothing itself.
            #[allow(clippy::disallowed_methods, reason = "only asks whether it is a link")]
            let is_link = path.is_symlink();
            if is_link && !changed && !is_likely {
                continue;
            }
            return Err(lost(name));
        }
        if !is_kept(&path, &there)? {
            let size = files.metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?.len();
            unknown.push((path, belongs, is_likely || *changed || size <= MARKER, size));
        }
    }
    // The new version may have the same part of the game elsewhere. What is or may be the reader's is
    // kept anyway: a file that marks an ending may be empty, as many others are.
    let sizes: HashSet<_> = unknown.iter().map(|(.., size)| *size).collect();
    let mut known = HashSet::new();
    let elsewhere = new.files.walk(new_root).map_err(|e| e.to_string())?.into_iter().filter_map(Result::ok).map(|entry| entry.into_path());
    for path in elsewhere.chain(kept.iter().cloned()).filter(|path| files.is_file(path)) {
        if files.metadata(&path).is_ok_and(|meta| sizes.contains(&meta.len())) {
            known.extend(crate::installs::digest(&files, &path));
        }
    }
    let mut left = Vec::new();
    for file in unknown {
        let digest = crate::installs::digest(&files, &file.0).map_err(|e| format!("{}: {e}", file.0.display()))?;
        if file.2 || !known.contains(&digest) {
            left.push(file);
        }
    }
    let size: u64 = left.iter().map(|(.., size)| size).sum();
    if left.len() > MOST_LEFT || size > MOST_LEFT_BYTES {
        let (count, size) = (left.len(), size / 1_000_000);
        return Err(format!("{count} files in it ({size} MB) aren’t in the new version, which is too much to back up."));
    }
    let back_up: Vec<_> = left
        .iter()
        .map(|(path, belongs, ..)| {
            let folder = belongs.rsplit_once('/').map_or("", |(folder, _)| folder);
            (path.clone(), Origin { folder: None, place: Some(Place::Left(folder.into())), name: None })
        })
        .collect();
    keep_backups(&files, &back_up, &backups)?;
    for folder in [new_root, &backups] {
        files.sync_drive(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    remove_managed_install(old_path, library_path, ad)?;
    Ok(left.len())
}
