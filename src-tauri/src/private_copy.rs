//! Gives a sandboxed title a copy of itself to change.
//!
//! A few games change their own files as part of the story: they add and delete files in a
//! `characters` folder, and stop when they can't. The installed game stays
//! read-only for them too. They run from a copy in VNCove's data, which lasts between launches.
//!
//! Only files that nothing runs may stay changed there, by the engine's `is_story_file`. Before
//! every launch all files are read, and all others are made the same as in the installed game again,
//! so what the reader approved is what runs. An update, or a font that VNCove adds, reaches the copy
//! the same way. If the copy can't be made to match, the game doesn't start.
//!
//! In `copies/<title>`:
//! - `files/game`: the copy, and the only folder here that the game can change.
//! - `files/made.json`: what the copy was made from. It is in `files` so that both are replaced in
//!   one step: `new` takes the place of `files`, which is `old` until then.
//! - `story/story.json`: what the story changed, for History. When a restore puts another version
//!   there, the next launch starts from that.
//!
//! Whoever calls this holds the title's lock; see `title_lock`.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::cores::{self, host, EngineCore};
use crate::db::Game;
use crate::game_files::{chosen, title_folder, GameFiles};
use crate::saves::{history, is_clutter};
use crate::security::{approval::is_plain_save, files::{self, path_of, Files}};
use crate::title_lock;

/// What VNCove knows about a copy, in the folder with it.
const MADE: &str = "made.json";
/// The file in History that says what the story changed.
pub const STORY: &str = "story.json";
/// History keeps every version of the changed files, so it leaves out a story with more in them.
const MOST_STORY: u64 = 16 * 1024 * 1024;
const BASE64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

/// Error `reset` returns when History can't take the reset back.
pub const TOO_MUCH_TO_KEEP: &str = "TOO_MUCH_TO_KEEP";

const FOLDER_MISSING: &str = "This title’s folder is missing. Open the title to choose where it is now, then reset the copy.";

/// What a copy was made from.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Made {
    /// The installed files.
    from: Files,
    /// The way from the title's folder to the one that holds its story files.
    root: String,
    /// The version of `STORY` that the copy has.
    story: String,
    /// It takes up space only where it differs from the installed game.
    shares_space: bool,
    /// The installed game ran without a sandbox since, and may have changed its own files.
    played_outside: bool,
}

/// What the story did, by a file's way from the title's `root`: its contents, or nothing if it
/// was deleted.
#[derive(Debug, Serialize, Deserialize)]
struct Story {
    /// False if it was too much to keep.
    whole: bool,
    files: BTreeMap<String, Option<String>>,
}

/// Whether this version of `STORY` holds nothing that a restore could bring back.
pub fn is_untouched(story: &[u8]) -> bool {
    serde_json::from_slice(story).is_ok_and(|story: Story| story.files.is_empty())
}

enum Change {
    Deleted,
    File(PathBuf),
    Contents(Vec<u8>),
}
type Changes = BTreeMap<String, Change>;

/// What a title's copy costs, for the reader.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Info {
    /// The folder in the copy that the story changes, once there is one.
    pub path: Option<String>,
    /// How much space it can take.
    pub bytes: u64,
    /// It shares its space with the installed game, apart from what changed.
    pub shares_space: bool,
}

struct Copy {
    core: &'static dyn EngineCore,
    files: GameFiles,
    installed: PathBuf,
    app_data: PathBuf,
    id: String,
    /// `copies/<title>`, by its real name. On Windows that also reaches files whose names or long
    /// ways there most programs can't use.
    place: PathBuf,
    /// The copy's name in `files`. Short, and the same for all versions.
    name: &'static str,
    root: String,
    /// Save folders, by their way from the title's folder.
    saves: Vec<PathBuf>,
}

fn place(app_data: &Path, game_id: &str) -> PathBuf {
    app_data.join("copies").join(game_id)
}

/// The folder of a title's copy, if it has one.
pub fn folder(app_data: &Path, game_id: &str) -> Option<PathBuf> {
    copy_in(&GameFiles::private_copy(app_data, game_id), &place(app_data, game_id).join("files"))
}

fn copy_in(files: &GameFiles, folder: &Path) -> Option<PathBuf> {
    files.items(folder).iter().find(|item| item.is_dir()).map(|item| item.path())
}

/// Whether a file, by its way from the folder with the story files, may differ from the installed one.
pub fn is_story(core: &dyn EngineCore, name: &str) -> bool {
    // On Windows, some of these would name another file than they seem to.
    let is_plain = |part: &str| !part.is_empty() && !part.ends_with(['.', ' ']) && !part.contains(['\\', ':', '\0']);
    name.split('/').all(is_plain) && core.is_story_file(name)
}

/// Whether this title runs from a private copy when it is sandboxed.
pub fn is_needed(game: &Game, installed: &Path, app_data: &Path) -> bool {
    cores::get_by_str(&game.engine).needs_own_copy(installed, folder(app_data, &game.id).is_some())
}

/// Bring a title's copy up to date, or make it, and say what to open instead of the installed
/// game. Nothing if this title runs from its own folder.
pub fn prepare(game: &Game, app_data: &Path) -> Result<Option<PathBuf>, String> {
    let Some(copy) = Copy::of(game, app_data) else { return Ok(None) };
    copy.prepare().map_err(cannot_prepare)?;
    let folder = place(app_data, &game.id).join("files").join(copy.name);
    host::also_runs_from(&game.path, &folder);
    let inside = Path::new(&game.path).strip_prefix(&copy.installed).unwrap_or(Path::new(""));
    // Joining an empty path would add a slash.
    Ok(Some(if inside.as_os_str().is_empty() { folder } else { folder.join(inside) }))
}

fn cannot_prepare(e: String) -> String {
    format!("VNCove couldn’t prepare this game’s private copy. {e}")
}

/// Tell the rest of VNCove where a title's running copy is found.
pub fn note_folder(game: &Game, app_data: &Path) {
    if let Some(folder) = folder(app_data, &game.id).filter(|_| game.sandboxed) {
        host::also_runs_from(&game.path, &folder);
    }
}

/// Note what the story has changed so far. Returns the folder with the note, for History, or
/// nothing if this title has no copy.
pub fn note_story(game: &Game, app_data: &Path) -> Result<Option<PathBuf>, String> {
    let Some(copy) = Copy::of(game, app_data) else { return Ok(None) };
    // A game that is running may delete a file while this looks. The last note stays, then. One that
    // was closed may have left files that can't be read.
    if copy.note().is_err() && copy.require_closed().is_ok() {
        let _ = copy.files.regain(&copy.place).map_err(|e| failed(&copy.place, e)).and_then(|()| copy.note());
    }
    if !copy.files.is_file(&copy.story_file()) {
        copy.write_story(&Changes::new())?;
    }
    Ok(Some(copy.place.join("story")))
}

/// Start the story's files over at the next launch. The reader's saves stay, and History can take
/// this back. Where it can't, because the story changed too much, `anyway` says to go on.
pub fn reset(game: &Game, app_data: &Path, anyway: bool) -> Result<(), String> {
    let copy = Copy::of(game, app_data).ok_or("This title has no private copy.")?;
    copy.require_closed()?;
    if !chosen::exists(Path::new(&game.path)) {
        return Err(FOLDER_MISSING.into());
    }
    if copy.current().is_some() {
        // An update or a restore may still have to reach the copy.
        copy.prepare().map_err(cannot_prepare)?;
        copy.note()?;
        if !anyway && !copy.story()?.whole {
            return Err(TOO_MUCH_TO_KEEP.into());
        }
    }
    history::protect(game, app_data, "Before resetting the game’s files")?;
    copy.write_story(&Changes::new()).map(drop)
}

/// The installed game is about to run without its sandbox. What it does to its files there is
/// another story than the copy's.
pub fn note_played_outside(app_data: &Path, game_id: &str) -> Result<(), String> {
    let files = GameFiles::private_copy(app_data, game_id);
    let path = place(app_data, game_id).join("files").join(MADE);
    if let Some(made) = read_made(&files, &path) {
        write_made(&files, &path, &Made { played_outside: true, ..made })?;
    }
    Ok(())
}

/// Delete a title's copy and all that is known about it.
pub fn remove(app_data: &Path, game_id: &str) {
    let (files, place) = (GameFiles::private_copy(app_data, game_id), place(app_data, game_id));
    let _ = files.regain(&place);
    let _ = files.remove_dir_all(&place);
}

/// What the reader should know about this title's copy. Nothing if it doesn't get one.
pub fn info(game: &Game, app_data: &Path) -> Option<Info> {
    let copy = Copy::of(game, app_data)?;
    let made = copy.made();
    // After an update, the copy is still that of the version before until the next launch.
    let root = made.as_ref().map_or(&copy.root, |made| &made.root);
    let path = folder(app_data, &game.id).map(|folder| if root.is_empty() { folder } else { folder.join(root) });
    Some(Info {
        shares_space: path.is_some() && made.as_ref().is_some_and(|made| made.shares_space),
        path: path.map(|path| path.to_string_lossy().into_owned()),
        bytes: copy.files.size(&copy.installed),
    })
}

fn read_made(files: &GameFiles, path: &Path) -> Option<Made> {
    serde_json::from_slice(&files.read(path).ok()?).ok()
}

fn write_made(files: &GameFiles, path: &Path, made: &Made) -> Result<(), String> {
    let text = serde_json::to_vec(made).map_err(|e| e.to_string())?;
    files.write(path, &text).map_err(|e| e.to_string())
}

fn hash(bytes: &[u8]) -> String {
    files::hex(sha2::Sha256::new_with_prefix(bytes))
}

/// `name` from `root` on, if it lies there.
fn below<'a>(root: &str, name: &'a str) -> Option<&'a str> {
    if root.is_empty() { Some(name) } else { name.strip_prefix(root)?.strip_prefix('/') }
}

fn failed(path: &Path, e: io::Error) -> String {
    match e.kind() {
        io::ErrorKind::StorageFull => "There isn’t enough free space for it.".into(),
        _ => format!("{}: {e}", path.display()),
    }
}

impl Copy {
    fn of(game: &Game, app_data: &Path) -> Option<Self> {
        let core = cores::get_by_str(&game.engine);
        let installed = title_folder(Path::new(&game.path));
        if !game.sandboxed || !is_needed(game, &installed, app_data) {
            return None;
        }
        let real = chosen::real(app_data).unwrap_or_else(|_| app_data.to_path_buf());
        let way = |path: &Path| path.strip_prefix(&installed).ok().map(Path::to_path_buf);
        let root = core.project_root(&installed).ok().and_then(|root| way(&root)).unwrap_or_default();
        Some(Self {
            core,
            files: GameFiles::title(&installed).and_all(GameFiles::private_copy(&real, &game.id)),
            place: place(&real, &game.id),
            app_data: app_data.to_path_buf(),
            id: game.id.clone(),
            // macOS tells an app by the end of its name.
            name: if installed.extension().is_some_and(|end| end.eq_ignore_ascii_case("app")) { "game.app" } else { "game" },
            root: root.to_str()?.replace('\\', "/"),
            saves: core.writable_dirs(&installed).iter().filter_map(|dir| way(dir)).collect(),
            installed,
        })
    }

    /// The copy as it is now, whatever version it is of.
    fn current(&self) -> Option<PathBuf> {
        copy_in(&self.files, &self.place.join("files"))
    }

    fn story_file(&self) -> PathBuf {
        self.place.join("story").join(STORY)
    }

    fn made(&self) -> Option<Made> {
        read_made(&self.files, &self.place.join("files").join(MADE))
    }

    fn is_story(&self, name: &str) -> bool {
        is_story(self.core, name)
    }

    /// Saves, logs and what file managers leave behind. The copy has its own.
    fn is_aside(&self, folder: &Path, path: &Path, name: &str) -> bool {
        let is_save = |dir: &PathBuf| path.strip_prefix(folder.join(dir)).is_ok_and(is_plain_save);
        is_clutter(name.rsplit('/').next().unwrap_or(name)) || self.core.changes_while_playing(name) || self.saves.iter().any(is_save)
    }

    /// The files of a copy, and which of them are neither links nor something the system would run.
    /// With `story`, only those that the story may change, from that folder on.
    fn list_copy(&self, folder: &Path, story: Option<&str>) -> Result<(Files, BTreeSet<String>), String> {
        let plain = RefCell::new(BTreeSet::new());
        let list = Files::list(&self.files, folder, |path, name, is_program| {
            if story.is_some_and(|root| !below(root, name).is_some_and(|name| self.is_story(name))) {
                return true;
            }
            if !is_program {
                plain.borrow_mut().insert(name.to_string());
            }
            !is_program && self.is_aside(folder, path, name)
        })?;
        Ok((list, plain.into_inner()))
    }

    /// Write down what the story changed in the copy, unless it is to be changed by a restore first.
    fn note(&self) -> Result<(), String> {
        let (Some(mut made), Some(folder)) = (self.made(), self.current()) else { return Ok(()) };
        if made.played_outside || self.restored(&made).is_some() {
            return Ok(());
        }
        let (now, plain) = self.list_copy(&folder, Some(&made.root))?;
        let story = self.write_story(&self.changes(&folder, &made.root, &now, &plain, &made.from, &made.root))?;
        if story != made.story {
            made.story = story;
            write_made(&self.files, &self.place.join("files").join(MADE), &made)?;
        }
        Ok(())
    }

    /// What the story did in a copy whose story files lie in `root`, compared to `from`, where they
    /// lie in `from_root`.
    fn changes(&self, folder: &Path, root: &str, now: &Files, plain: &BTreeSet<String>, from: &Files, from_root: &str) -> Changes {
        let story = |root, name| below(root, name).filter(|name| self.is_story(name));
        let named = |root: &str, name: &str| if root.is_empty() { name.to_string() } else { format!("{root}/{name}") };
        let changed = now.0.iter().filter(|(name, _)| plain.contains(*name)).filter_map(|(name, entry)| {
            let own = story(root, name)?;
            let same = from.0.get(&named(from_root, own)).is_some_and(|before| before == entry);
            (!same).then(|| (own.to_string(), Change::File(folder.join(name))))
        });
        let deleted = from.0.keys().filter_map(|name| {
            let own = story(from_root, name)?;
            (!now.0.contains_key(&named(root, own))).then(|| (own.to_string(), Change::Deleted))
        });
        changed.chain(deleted).collect()
    }

    /// Write down what the story changed, and return what `Made::story` says for it.
    fn write_story(&self, changes: &Changes) -> Result<String, String> {
        let mut story = Story { whole: true, files: BTreeMap::new() };
        let mut size = 0;
        for (name, change) in changes {
            let contents = match change {
                Change::Deleted => None,
                Change::Contents(bytes) => Some(bytes.clone()),
                Change::File(path) => {
                    size += self.files.metadata(path).map_err(|e| failed(path, e))?.len();
                    if size > MOST_STORY {
                        story = Story { whole: false, files: BTreeMap::new() };
                        break;
                    }
                    Some(self.files.read(path).map_err(|e| failed(path, e))?)
                }
            };
            story.files.insert(name.clone(), contents.map(|bytes| BASE64.encode(bytes)));
        }
        let text = serde_json::to_vec(&story).map_err(|e| e.to_string())?;
        let path = self.story_file();
        if self.files.read(&path).ok().as_ref() != Some(&text) {
            let folder = path.parent().unwrap_or(&self.place);
            self.files.create_dir_all(folder).and_then(|()| self.files.write(&path, &text)).map_err(|e| failed(&path, e))?;
        }
        Ok(hash(&text))
    }

    fn story(&self) -> Result<Story, String> {
        let path = self.story_file();
        let text = self.files.read(&path).map_err(|e| failed(&path, e))?;
        serde_json::from_slice(&text).map_err(|e| format!("{}: {e}", path.display()))
    }

    fn read_story(&self) -> Option<(String, Changes)> {
        let text = self.files.read(&self.story_file()).ok()?;
        let story: Story = serde_json::from_slice(&text).ok().filter(|story: &Story| story.whole)?;
        let change = |(name, contents): (String, Option<String>)| {
            let change = match contents {
                Some(contents) => Change::Contents(BASE64.decode(contents).ok()?),
                None => Change::Deleted,
            };
            Some((name, change))
        };
        Some((hash(&text), story.files.into_iter().map(change).collect::<Option<_>>()?))
    }

    /// Another version of the story, which a restore or a reset put there since.
    fn restored(&self, made: &Made) -> Option<Changes> {
        self.read_story().filter(|(version, _)| *version != made.story).map(|(_, changes)| changes)
    }

    fn prepare(&self) -> Result<(), String> {
        self.require_closed()?;
        self.finish()?;
        let installed = Files::list(&self.files, &self.installed, |path, name, _| self.is_aside(&self.installed, path, name))?;
        let made = self.made();
        let restored = made.as_ref().and_then(|made| self.restored(made));
        let is_current = |made: &Made| !made.played_outside && made.root == self.root && made.from == installed;
        let current = self.current().filter(|folder| folder.ends_with(self.name));
        if let Some(folder) = current.filter(|_| restored.is_none() && made.as_ref().is_some_and(is_current)) {
            let (now, plain) = self.list_copy(&folder, None)?;
            let wrong = self.wrong(&now, &plain, &installed);
            // Whatever was put right is read again.
            if wrong.is_empty() || self.repair(&folder, &wrong, &now, &installed).is_ok() && self.matches(&folder, &installed)? {
                return Ok(());
            }
        }
        self.replace(made, restored, installed)
    }

    fn matches(&self, folder: &Path, installed: &Files) -> Result<bool, String> {
        let (now, plain) = self.list_copy(folder, None)?;
        Ok(self.wrong(&now, &plain, installed).is_empty())
    }

    /// The files that have to be the same as in the installed game, and aren't.
    fn wrong(&self, now: &Files, plain: &BTreeSet<String>, installed: &Files) -> BTreeSet<String> {
        let is_story = |name: &str| below(&self.root, name).is_some_and(|name| self.is_story(name));
        let names: BTreeSet<_> = now.0.keys().chain(installed.0.keys()).collect();
        let is_wrong = |name: &&String| {
            let (here, there) = (now.0.get(*name), installed.0.get(*name));
            let may_differ = is_story(name) && (here.is_none() || plain.contains(*name));
            !may_differ && here != there
                // A program where the story's own file was.
                || is_story(name) && here.is_some() && !plain.contains(*name)
        };
        names.into_iter().filter(is_wrong).cloned().collect()
    }

    /// Put these files right one by one, which is quicker than a whole new copy.
    fn repair(&self, folder: &Path, wrong: &BTreeSet<String>, now: &Files, installed: &Files) -> Result<(), String> {
        for name in wrong {
            let path = folder.join(path_of(name));
            let gone = if now.0.contains_key(name) { self.files.remove_known(&path) } else { self.files.remove_dir_all(&path) };
            gone.map_err(|e| failed(&path, e))?;
        }
        for name in wrong.iter().filter(|name| installed.0.contains_key(*name)) {
            self.bring(name, folder)?;
        }
        Ok(())
    }

    /// Copy one installed file to the copy in `folder`. Says whether they share their space.
    fn bring(&self, name: &str, folder: &Path) -> Result<bool, String> {
        let way = path_of(name);
        let (from, to) = (self.installed.join(&way), folder.join(&way));
        self.files.create_dir_all(to.parent().unwrap_or(folder)).map_err(|e| failed(&to, e))?;
        // The story's files are never programs in the copy, whatever an archive says of them.
        if below(&self.root, name).is_some_and(|name| self.is_story(name)) {
            return self.files.copy(&from, &to).map(|()| true).map_err(|e| failed(&to, e));
        }
        self.files.clone_file(&from, &to).map_err(|e| failed(&to, e))
    }

    /// A game that is running could change its files after they were checked, or lose them.
    fn require_closed(&self) -> Result<(), String> {
        title_lock::require_closed(&self.app_data, &self.id)?;
        #[cfg(test)]
        if tests::NOTHING_RUNS.get() {
            return Ok(());
        }
        let files = place(&self.app_data, &self.id).join("files");
        let running = host::find_pids_for_game(&files.to_string_lossy());
        if running.is_empty() { Ok(()) } else { Err("Close the game first.".into()) }
    }

    /// Make a new copy, with the story so far, in place of the old one.
    fn replace(&self, made: Option<Made>, restored: Option<Changes>, installed: Files) -> Result<(), String> {
        let [current, new, old] = ["files", "new", "old"].map(|part| self.place.join(part));
        let before = self.current().map(|folder| {
            // Without a note, the copy itself shows where its story files are.
            let found = || {
                let root = self.core.project_root(&folder).ok()?;
                Some(root.strip_prefix(&folder).ok()?.to_str()?.replace('\\', "/"))
            };
            let root = made.as_ref().map_or_else(|| found().unwrap_or_default(), |made| made.root.clone());
            (folder, root)
        });
        let changes = match (restored, &before) {
            (Some(changes), _) => changes,
            (None, Some((folder, root))) => {
                let (now, plain) = self.list_copy(folder, Some(root))?;
                let (from, from_root) = match &made {
                    Some(made) if !made.played_outside => (&made.from, &made.root),
                    _ => (&installed, &self.root),
                };
                self.changes(folder, root, &now, &plain, from, from_root)
            }
            (None, None) => self.read_story().map(|(_, changes)| changes).unwrap_or_default(),
        };

        let folder = new.join(self.name);
        self.files.create_dir_all(&folder).map_err(|e| failed(&folder, e))?;
        let make = || {
            let shares_space = self.fill(&folder, &installed, &changes, before.as_ref().map(|(folder, root)| (&**folder, &**root)))?;
            if !self.matches(&folder, &installed)? {
                return Err("The copy isn’t the same as the installed game.".into());
            }
            let story = self.write_story(&changes)?;
            let made = Made { from: installed, root: self.root.clone(), story, shares_space, played_outside: false };
            write_made(&self.files, &new.join(MADE), &made)?;
            self.files.sync_drive(&new).map_err(|e| failed(&new, e))
        };
        make().inspect_err(|_| drop(self.files.remove_dir_all(&new)))?;

        // From here on `finish` can always tell which one is whole.
        let rename = |from: &Path, to: &Path| self.files.rename(from, to).map_err(|e| failed(from, e));
        if self.files.is_dir(&current) {
            rename(&current, &old)?;
        }
        rename(&new, &current)?;
        let _ = self.files.remove_dir_all(&old);
        Ok(())
    }

    /// Says whether the new copy shares its space with the installed game.
    fn fill(&self, folder: &Path, installed: &Files, changes: &Changes, before: Option<(&Path, &str)>) -> Result<bool, String> {
        let mut shares_space = true;
        for name in installed.0.keys() {
            shares_space &= self.bring(name, folder)?;
        }
        let root = if self.root.is_empty() { folder.to_path_buf() } else { folder.join(&self.root) };
        let put = |to: &Path, change: &Change| {
            if let Change::Deleted = change {
                return self.files.remove_file(to);
            }
            self.files.create_dir_all(to.parent().unwrap_or(folder))?;
            match change {
                Change::Contents(bytes) => self.files.write(to, bytes),
                Change::File(from) => self.files.copy(from, to),
                Change::Deleted => Ok(()),
            }
        };
        for (name, change) in changes.iter().filter(|(name, _)| self.is_story(name)) {
            put(&root.join(name), change).map_err(|e| failed(&root.join(name), e))?;
        }
        let Some((before, before_root)) = before else { return Ok(shares_space) };
        for dir in &self.saves {
            // The save folder may have moved along with the folder it is in.
            let way = dir.strip_prefix(&self.root).unwrap_or(dir);
            let from = if before_root.is_empty() { before.join(way) } else { before.join(before_root).join(way) };
            for entry in self.files.files(&from).filter(|entry| entry.file_type().is_file()) {
                let Some(way) = entry.path().strip_prefix(&from).ok().filter(|way| is_plain_save(way)) else { continue };
                let to = folder.join(dir).join(way);
                put(&to, &Change::File(entry.path().to_path_buf())).map_err(|e| failed(&to, e))?;
            }
        }
        Ok(shares_space)
    }

    /// Get the copy ready to be looked at, and clean up after a launch that was cut short while it replaced the copy.
    fn finish(&self) -> Result<(), String> {
        // The game may have made a folder that can't be read or changed.
        if self.files.is_dir(&self.place) {
            self.files.regain(&self.place).map_err(|e| failed(&self.place, e))?;
        }
        let [current, new, old] = ["files", "new", "old"].map(|part| self.place.join(part));
        if !self.files.is_dir(&current) && self.files.is_dir(&old) {
            self.files.rename(&old, &current).map_err(|e| failed(&old, e))?;
        }
        for part in [new, old].iter().filter(|part| self.files.is_dir(part)) {
            self.files.remove_dir_all(part).map_err(|e| failed(part, e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
