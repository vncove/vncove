//! Local, per-title Ren'Py history. The renderer only supplies record IDs.
//! Slot contents remain opaque and identical blobs are shared across moments and mirrors.
use super::{places, storage::stage_as, Place, Places};
use crate::{
    cores::renpy::saves as renpy,
    db::Game,
    game_files::{GameFiles, Staged},
    private_copy::STORY,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    io::{Cursor, Read},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};

type Result<T> = std::result::Result<T, String>;
static LOCK: Mutex<()> = Mutex::new(());
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq, Debug)]
struct File {
    dir: PathBuf,
    name: String,
    blob: i64,
    modified: SystemTime,
    /// The folder in terms that still hold after an update.
    #[serde(default)]
    place: Option<Place>,
}
type Files = Vec<File>;
#[derive(Serialize)]
pub struct Slot {
    index: usize,
    slot: String,
    label: Option<String>,
    auto: bool,
    missing: bool,
    /// The other copy that Ren’Py keeps, listed because it isn’t the same as the slot’s own file.
    second_copy: bool,
}
#[derive(Serialize)]
pub struct Moment {
    id: i64,
    at: String,
    reason: String,
    pinned: bool,
    slots: Vec<Slot>,
    progress: bool,
    single: bool,
}
#[derive(Serialize, Default)]
pub struct Listing {
    moments: Vec<Moment>,
    undo: Option<String>,
    selected: Option<String>,
    /// What the reader should know about a restore that worked.
    notice: Option<String>,
}

fn slot(name: &str) -> bool {
    name.ends_with(".save")
        && !name.starts_with(['.', '_'])
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.contains(".conflict_")
}
fn progress(name: &str) -> bool {
    matches!(name, "persistent" | "persistent.bak" | STORY)
}
fn tells_a_story(db: &Connection, file: &File) -> Result<bool> {
    Ok(file.name == STORY && !crate::private_copy::is_untouched(&bytes(db, file.blob)?))
}
/// A title's save folders by their real names, and the only way to the files in them.
struct Folders {
    places: Places,
    files: GameFiles,
    dirs: Vec<PathBuf>,
}
impl Folders {
    /// Files noted in an earlier build of the title, in the folders that took their place.
    fn bring_up_to_date(&self, files: &mut Files) {
        for file in files.iter_mut().filter(|file| !self.dirs.contains(&file.dir)) {
            let now = file.place.as_ref().and_then(|place| self.places.find(place, &file.name));
            if let Some(dir) = now.and_then(|dir| self.files.real(&dir).ok()).filter(|dir| self.dirs.contains(dir)) {
                file.dir = dir;
            }
        }
        // Two folders may have become one.
        files.sort_by(|a, b| (&a.dir, &a.name, b.modified).cmp(&(&b.dir, &b.name, a.modified)));
        files.dedup_by(|a, b| (&a.dir, &a.name) == (&b.dir, &b.name));
    }
}
impl std::ops::Deref for Folders {
    type Target = [PathBuf];
    fn deref(&self) -> &[PathBuf] {
        &self.dirs
    }
}
fn folders(game: &Game, ad: &Path) -> Result<Folders> {
    let places = places(game, ad);
    let files = places.files.clone();
    let mut found = BTreeSet::new();
    // What the story changed belongs to the progress in `persistent`, so both go back together.
    if let Some(story) = crate::private_copy::note_story(game, ad)? {
        found.insert(files.real(&story).map_err(err)?);
    }
    for dir in &places.dirs {
        if dir.file_name().is_some_and(|s| s.eq_ignore_ascii_case("tokens")) {
            continue;
        }
        for path in [dir.clone(), dir.join("sync")] {
            files.check_save_folder(&path)?;
            if files.is_dir(&path) {
                found.insert(files.real(&path).map_err(err)?);
            }
        }
    }
    Ok(Folders { places, files, dirs: found.into_iter().collect() })
}
fn database(game: &Game, ad: &Path) -> Result<Connection> {
    if game.engine != "renpy"
        || game.id.is_empty()
        || game.id.starts_with('.')
        || game.id.contains(['/', '\\', ':'])
    {
        return Err("Invalid Ren’Py title".into());
    }
    let root = ad.join("save_history").join(&game.id);
    GameFiles::default().and(ad).create_dir_all(&root).map_err(err)?;
    let db = Connection::open(root.join(if game.sandboxed {
        "sandbox.sqlite"
    } else {
        "system.sqlite"
    }))
    .map_err(err)?;
    schema(&db)?;
    Ok(db)
}
fn schema(db: &Connection) -> Result<()> {
    db.execute_batch("CREATE TABLE IF NOT EXISTS blobs(id INTEGER PRIMARY KEY, digest INTEGER, data BLOB, label TEXT);
 CREATE INDEX IF NOT EXISTS by_digest ON blobs(digest);
 CREATE TABLE IF NOT EXISTS moments(id INTEGER PRIMARY KEY, at TEXT, reason TEXT, pinned INTEGER DEFAULT 0, files TEXT);
 CREATE TABLE IF NOT EXISTS undo(id INTEGER PRIMARY KEY, before_id INTEGER, after_files TEXT, action TEXT);
 CREATE TABLE IF NOT EXISTS staged(path TEXT PRIMARY KEY);
 CREATE TABLE IF NOT EXISTS restored(path TEXT, blob INTEGER, modified TEXT, at TEXT, PRIMARY KEY(path, blob, modified));
 CREATE TABLE IF NOT EXISTS removed(path TEXT PRIMARY KEY, at TEXT);").map_err(err)?;
    Ok(())
}
fn label(data: &[u8]) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).ok()?;
    let mut s = String::new();
    archive
        .by_name("extra_info")
        .ok()?
        .take(256)
        .read_to_string(&mut s)
        .ok()?;
    (!s.trim().is_empty()).then_some(s)
}
fn blob(db: &Connection, data: &[u8]) -> Result<i64> {
    // The hash is only an index. Compare every byte before reusing an object.
    let mut h = DefaultHasher::new();
    data.hash(&mut h);
    let digest = h.finish() as i64;
    if let Some(id) = db
        .query_row(
            "SELECT id FROM blobs WHERE digest=? AND data=?",
            params![digest, data],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
    {
        return Ok(id);
    }
    db.execute(
        "INSERT INTO blobs(digest,data,label) VALUES(?,?,?)",
        params![digest, data, label(data)],
    )
    .map_err(err)?;
    Ok(db.last_insert_rowid())
}
fn bytes(db: &Connection, id: i64) -> Result<Vec<u8>> {
    db.query_row("SELECT data FROM blobs WHERE id=?", [id], |r| r.get(0))
        .map_err(err)
}
fn scan(db: &Connection, dirs: &Folders) -> Result<Files> {
    let mut files = vec![];
    for dir in dirs.iter() {
        for item in dirs.files.list(dir).map_err(err)? {
            let name = item.name();
            if !slot(&name) && !progress(&name) {
                continue;
            }
            if !item.is_file() {
                return Err(format!("Unsafe save entry: {name}"));
            }
            let path = item.path();
            let modified = dirs.files.metadata(&path).and_then(|m| m.modified()).map_err(err)?;
            let data = dirs.files.read(&path).map_err(err)?;
            let after = dirs.files.metadata(&path).map_err(err)?;
            if after.len() != data.len() as u64 || after.modified().map_err(err)? != modified {
                return Err("A save changed while copying. Try again.".into());
            }
            files.push(File {
                dir: dir.clone(),
                place: dirs.places.place(&path),
                name,
                blob: blob(db, &data)?,
                modified,
            });
        }
    }
    files.sort_by(|a, b| (&a.dir, &a.name).cmp(&(&b.dir, &b.name)));
    Ok(files)
}
fn record(db: &Connection, files: &Files, reason: &str) -> Result<i64> {
    db.execute(
        "INSERT INTO moments(at,reason,files) VALUES(?,?,?)",
        params![
            chrono::Utc::now().to_rfc3339(),
            reason,
            serde_json::to_string(files).map_err(err)?
        ],
    )
    .map_err(err)?;
    Ok(db.last_insert_rowid())
}
fn read(db: &Connection, id: i64) -> Result<Files> {
    let raw: String = db
        .query_row("SELECT files FROM moments WHERE id=?", [id], |r| r.get(0))
        .map_err(err)?;
    serde_json::from_str(&raw).map_err(err)
}
fn capture(db: &mut Connection, dirs: &Folders, reason: &str) -> Result<()> {
    let tx = db.transaction().map_err(err)?;
    let files = scan(&tx, dirs)?;
    // What the story changed is worth keeping too, even before there are saves.
    let mut has_saves = false;
    for file in &files {
        has_saves |= file.name != STORY || tells_a_story(&tx, file)?;
    }
    if !has_saves && reason == "Manual safety copy" {
        return Err("No saves or progress found yet.".into());
    }
    let last: Option<i64> = tx
        .query_row("SELECT max(id) FROM moments", [], |r| r.get(0))
        .map_err(err)?;
    if has_saves
        && (reason != "During play"
            || last.map(|id| read(&tx, id)).transpose()?.as_ref() != Some(&files))
    {
        record(&tx, &files, reason)?;
    }
    tx.commit().map_err(err)
}
pub fn protect(game: &Game, ad: &Path, reason: &str) -> Result<()> {
    if game.engine != "renpy" {
        return Ok(());
    }
    let _guard = LOCK.lock().map_err(err)?;
    let mut db = database(game, ad)?;
    let dirs = folders(game, ad)?;
    remove_leftovers(&db, &dirs);
    capture(&mut db, &dirs, reason)
}
const DEVICE: &str = "Device copy · ";
/// Pin both versions as single-slot records. A remote filename never becomes a
/// local destination. Restoring either version always allocates an empty slot.
#[cfg(any(target_os = "macos", test))]
pub fn keep_both(game: &Game, ad: &Path, remote: &Path, key: &str) -> Result<String> {
    let _guard = LOCK.lock().map_err(err)?;
    let mut db = database(game, ad)?;
    let dirs = folders(game, ad)?;
    let tx = db.transaction().map_err(err)?;
    let mut local: Files = scan(&tx, &dirs)?
        .into_iter()
        .filter(|f| slot(&f.name) && renpy::slot_id_from_filename(&f.name) == key)
        .collect();
    if local.is_empty() {
        return Err("The local slot is no longer available.".into());
    }
    let mut remote_files = vec![];
    let sync = GameFiles::default().and(remote);
    for item in sync.list(remote).map_err(err)? {
        let name = item.name();
        if slot(&name) && renpy::slot_id_from_filename(&name) == key && item.is_file() {
            remote_files.push(item.path())
        }
    }
    if remote_files.len() != 1 {
        return Err("Could not identify one remote version. Refresh the comparison.".into());
    }
    let other = blob(&tx, &sync.read(&remote_files[0]).map_err(err)?)?;
    for side in ["This device", "Sync folder"] {
        if side == "Sync folder" {
            for f in &mut local {
                f.blob = other;
            }
        }
        let id = record(&tx, &local, &format!("{DEVICE}{side}"))?;
        tx.execute("UPDATE moments SET pinned=1 WHERE id=?", [id])
            .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok("Both versions pinned in History. Neither live slot changed.".into())
}
pub fn screenshot(game: &Game, ad: &Path, moment: i64, index: usize) -> Result<Vec<u8>> {
    let db = database(game, ad)?;
    let files = read(&db, moment)?;
    let file = files
        .get(index)
        .filter(|f| slot(&f.name))
        .ok_or("Invalid slot")?;
    let data = bytes(&db, file.blob)?;
    let mut archive = zip::ZipArchive::new(Cursor::new(&data)).map_err(err)?;
    let mut image = vec![];
    const LIMIT: u64 = 4 * 1024 * 1024;
    archive
        .by_name("screenshot.png")
        .map_err(err)?
        .take(LIMIT + 1)
        .read_to_end(&mut image)
        .map_err(err)?;
    if image.len() as u64 > LIMIT || !image.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("No supported screenshot".into());
    }
    Ok(image)
}
/// Ren’Py keeps every save twice: in the save folder and in `sync` inside it. The two differ after
/// one of them was restored or changed alone.
fn is_second_copy(files: &Files, file: &File) -> bool {
    file.dir.file_name().is_some_and(|name| name == "sync")
        && files.iter().any(|other| {
            other.name == file.name && other.blob != file.blob && Some(other.dir.as_path()) == file.dir.parent()
        })
}
fn list(db: &Connection, dirs: &Folders) -> Result<Listing> {
    let mut result = Listing {
        undo: db
            .query_row(
                "SELECT action FROM undo ORDER BY id DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?,
        ..Default::default()
    };
    let mut stmt = db
        .prepare("SELECT id,at,reason,pinned,files FROM moments ORDER BY id DESC")
        .map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let mut labels = BTreeMap::new();
    let mut missing = BTreeMap::new();
    while let Some(row) = rows.next().map_err(err)? {
        let files: Files =
            serde_json::from_str(&row.get::<_, String>(4).map_err(err)?).map_err(err)?;
        let mut seen = BTreeSet::new();
        let mut slots = vec![];
        let mut indices: Vec<_> = files.iter().enumerate().collect();
        indices.sort_by_key(|(_, f)| std::cmp::Reverse(f.modified));
        for (index, f) in indices {
            if !slot(&f.name) || !seen.insert((&f.name, f.blob)) {
                continue;
            }
            let label = if let Some(v) = labels.get(&f.blob) {
                Clone::clone(v)
            } else {
                let v: Option<String> = db
                    .query_row("SELECT label FROM blobs WHERE id=?", [f.blob], |r| r.get(0))
                    .map_err(err)?;
                labels.insert(f.blob, v.clone());
                v
            };
            let slot = renpy::slot_id_from_filename(&f.name);
            slots.push(Slot {
                index,
                label,
                auto: slot.starts_with("auto-") || slot.starts_with("quick-"),
                second_copy: is_second_copy(&files, f),
                slot,
                missing: *missing
                    .entry(f.name.clone())
                    .or_insert_with(|| !dirs.iter().any(|d| dirs.files.is_file(&d.join(&f.name)))),
            });
        }
        let mut has_progress = files.iter().any(|f| f.name == "persistent");
        for file in &files {
            has_progress = has_progress || tells_a_story(db, file)?;
        }
        let reason: String = row.get(2).map_err(err)?;
        result.moments.push(Moment {
            single: reason.starts_with(DEVICE),
            id: row.get(0).map_err(err)?,
            at: row.get(1).map_err(err)?,
            reason,
            pinned: row.get(3).map_err(err)?,
            progress: has_progress,
            slots,
        });
    }
    Ok(result)
}
fn matching(a: &Files, b: &Files) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.dir == y.dir && x.name == y.name && x.blob == y.blob)
}

fn same_times(a: &Files, b: &Files) -> bool {
    a.iter().zip(b).all(|(x, y)| x.modified == y.modified)
}

const STAGED: &str = ".vncove-restore-";
const STAGED_SUFFIX: &str = ".tmp";

fn is_staged_name(name: &str) -> bool {
    name.strip_prefix(STAGED)
        .and_then(|rest| rest.strip_suffix(STAGED_SUFFIX))
        .is_some_and(|hex| {
            hex.len() == 32 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
}

/// Name one temporary file per folder given, and record the names before any file exists.
/// The returned transaction holds the write lock without removing `staged` rows yet, so another
/// copy of VNCove can't clean up active temp files while they are being staged.
fn reserve_staged<'a>(db: &'a Connection, dirs: &[&Path]) -> Result<(Transaction<'a>, Vec<PathBuf>)> {
    let names: Vec<_> = dirs
        .iter()
        .map(|dir| {
            dir.join(format!(
                "{STAGED}{}{STAGED_SUFFIX}",
                uuid::Uuid::new_v4().simple()
            ))
        })
        .collect();
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(err)?;
    for name in &names {
        tx.execute(
            "INSERT INTO staged(path) VALUES(?)",
            [name.to_str().ok_or("Unsupported save folder")?],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(err)?;
    Ok((tx, names))
}

/// Start a write transaction that forgets `names` from `staged` on commit. If the transaction
/// rolls back or the process is killed, `names` remain recorded for `remove_leftovers`.
fn begin_unstage<'a>(db: &'a Connection, names: &[PathBuf]) -> Result<Transaction<'a>> {
    let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(err)?;
    for name in names {
        tx.execute(
            "DELETE FROM staged WHERE path=?",
            [name.to_str().ok_or("Unsupported save folder")?],
        )
        .map_err(err)?;
    }
    Ok(tx)
}

/// Name one temporary file per folder given, and record the names before any file exists.
/// The returned transaction forgets them on commit, so a restore that is killed or fails
/// leaves the record behind for `remove_leftovers`. Holding it also shows that this restore
/// is still running: another copy of VNCove can't get the write lock to clean up.
fn reserve<'a>(db: &'a Connection, dirs: &[&Path]) -> Result<(Transaction<'a>, Vec<PathBuf>)> {
    let (tx, names) = reserve_staged(db, dirs)?;
    for name in &names {
        tx.execute(
            "DELETE FROM staged WHERE path=?",
            [name.to_str().ok_or("Unsupported save folder")?],
        )
        .map_err(err)?;
    }
    Ok((tx, names))
}

/// Remove temporary files from a restore that was cut short. Only exact paths this title's
/// history recorded that match VNCove's staged filename pattern are touched, never live saves,
/// symlinks, or files that merely look similar. Best effort: a file that can't be removed
/// stays recorded for next time.
fn remove_leftovers(db: &Connection, dirs: &Folders) {
    let clean = || -> Result<()> {
        let none: bool = db
            .query_row("SELECT NOT EXISTS(SELECT 1 FROM staged)", [], |r| r.get(0))
            .map_err(err)?;
        if none {
            return Ok(());
        }
        let tx = Transaction::new_unchecked(db, TransactionBehavior::Immediate).map_err(err)?;
        let paths: Vec<String> = tx
            .prepare("SELECT path FROM staged")
            .and_then(|mut s| s.query_map([], |r| r.get(0))?.collect())
            .map_err(err)?;
        for name in paths {
            let path = Path::new(&name);
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_staged_name(file_name) {
                continue;
            }
            let Some(dir) = dirs.iter().find(|d| path.parent() == Some(d.as_path())) else {
                continue;
            };
            let target = dir.join(file_name);
            if target.as_os_str() != path.as_os_str() {
                continue;
            }
            let gone = match dirs.files.metadata(&target) {
                Ok(meta) => meta.is_file() && dirs.files.remove_file(&target).is_ok(),
                Err(e) => e.kind() == std::io::ErrorKind::NotFound,
            };
            if gone {
                tx.execute("DELETE FROM staged WHERE path=?", [&name]).map_err(err)?;
            }
        }
        tx.commit().map_err(err)
    };
    if let Err(e) = clean() {
        eprintln!("Couldn’t clean up after an interrupted restore: {e}");
    }
}

/// When each save was put back by a restore, for saves unchanged since. They keep their
/// original dates, so sync needs this to know the reader chose them more recently.
pub fn restored(game: &Game, ad: &Path) -> Result<super::spark_sync::Restored> {
    let _guard = LOCK.lock().map_err(err)?;
    let db = database(game, ad)?;
    restored_from_db(&db, &places(game, ad).files)
}

/// When a restore to before they were made removed these slots, for those that haven't been saved
/// since.
pub fn removed(game: &Game, ad: &Path) -> Result<super::spark_sync::Restored> {
    let _guard = LOCK.lock().map_err(err)?;
    let db = database(game, ad)?;
    let places = places(game, ad);
    let mut stmt = db.prepare("SELECT path,at FROM removed").map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let mut result = super::spark_sync::Restored::new();
    while let Some(row) = rows.next().map_err(err)? {
        let path = PathBuf::from(row.get::<_, String>(0).map_err(err)?);
        if places.place_of(&path).is_some() && !places.files.exists(&path) {
            result.insert(path, serde_json::from_str(&row.get::<_, String>(1).map_err(err)?).map_err(err)?);
        }
    }
    Ok(result)
}

/// Remember when a restore put these saves back, though they are in another folder now.
pub fn note_restored(game: &Game, ad: &Path, saves: &super::spark_sync::Restored) -> Result<()> {
    if saves.is_empty() {
        return Ok(());
    }
    let _guard = LOCK.lock().map_err(err)?;
    let mut db = database(game, ad)?;
    let files = places(game, ad).files;
    let tx = db.transaction().map_err(err)?;
    for (path, at) in saves {
        let path = files.real(path).map_err(err)?;
        let modified = files.metadata(&path).and_then(|m| m.modified()).map_err(err)?;
        let id = blob(&tx, &files.read(&path).map_err(err)?)?;
        tx.execute(
            "INSERT OR REPLACE INTO restored(path,blob,modified,at) VALUES(?,?,?,?)",
            params![
                path.to_str().ok_or("Unsupported save folder")?,
                id,
                serde_json::to_string(&modified).map_err(err)?,
                serde_json::to_string(at).map_err(err)?
            ],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// Remember that these slots were removed by a restore, though in another folder.
pub fn note_removed(game: &Game, ad: &Path, slots: &super::spark_sync::Restored) -> Result<()> {
    if slots.is_empty() {
        return Ok(());
    }
    let _guard = LOCK.lock().map_err(err)?;
    let mut db = database(game, ad)?;
    let tx = db.transaction().map_err(err)?;
    for (path, at) in slots {
        let path = path.to_str().ok_or("Unsupported save folder")?;
        tx.execute("INSERT OR REPLACE INTO removed(path,at) VALUES(?,?)", params![path, serde_json::to_string(at).map_err(err)?])
            .map_err(err)?;
    }
    tx.commit().map_err(err)
}

/// Take what is known about restores along to a new build of the title, once its saves are there
/// and before the old one goes.
pub fn follow_update(old: &Game, new: &Game, ad: &Path) -> Result<()> {
    if old.engine != "renpy" || new.engine != "renpy" {
        return Ok(());
    }
    for sandboxed in [true, false] {
        let [old, new] = [old, new].map(|game| Game { sandboxed, ..game.clone() });
        let (from, to) = (places(&old, ad), places(&new, ad));
        // The rest stays where it is.
        let moved = |(path, at): (PathBuf, SystemTime)| {
            let place = from.place(&path).filter(|place| matches!(place, Place::Game(_) | Place::Title(_)))?;
            let name = path.file_name()?;
            let dir = to.files.real(&to.find(&place, name.to_str()?)?).ok()?;
            Some((dir.join(name), at))
        };
        let restored = restored(&old, ad)?.into_iter().filter_map(moved).filter(|(path, _)| to.files.is_file(path));
        note_restored(&new, ad, &restored.collect())?;
        note_removed(&new, ad, &removed(&old, ad)?.into_iter().filter_map(moved).collect())?;
    }
    Ok(())
}

fn restored_from_db(db: &Connection, files: &GameFiles) -> Result<super::spark_sync::Restored> {
    let mut stmt = db.prepare("SELECT path,blob,modified,at FROM restored").map_err(err)?;
    let mut rows = stmt.query([]).map_err(err)?;
    let mut result = super::spark_sync::Restored::new();
    while let Some(row) = rows.next().map_err(err)? {
        let path = PathBuf::from(row.get::<_, String>(0).map_err(err)?);
        let modified: SystemTime =
            serde_json::from_str(&row.get::<_, String>(2).map_err(err)?).map_err(err)?;
        let at = match row.get_ref(3).map_err(err)? {
            rusqlite::types::ValueRef::Text(raw) => {
                serde_json::from_slice::<SystemTime>(raw).map_err(err)?
            }
            rusqlite::types::ValueRef::Integer(secs) => {
                std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs.max(0) as u64)
            }
            _ => return Err("Invalid restore timestamp".into()),
        };
        let unchanged = files.metadata(&path).and_then(|m| m.modified()).ok() == Some(modified)
            && files.read(&path).ok() == Some(bytes(db, row.get(1).map_err(err)?)?);
        if unchanged {
            result
                .entry(path)
                .and_modify(|cur| {
                    if at > *cur {
                        *cur = at;
                    }
                })
                .or_insert(at);
        }
    }
    Ok(result)
}

fn persist_file(path: &Path, exists: bool, temp: Staged) -> Result<std::fs::File> {
    if exists {
        temp.persist(path).map_err(err)
    } else {
        temp.persist_noclobber(path).map_err(err)
    }
}

fn apply(db: &Connection, dirs: &Folders, before: &Files, target: &Files) -> Result<bool> {
    apply_with(db, dirs, before, target, persist_file)
}

/// Says whether all the files got their own dates, which Ren'Py and Continue both go by.
fn apply_with(
    db: &Connection,
    dirs: &Folders,
    before: &Files,
    target: &Files,
    mut persist: impl FnMut(&Path, bool, Staged) -> Result<std::fs::File>,
) -> Result<bool> {
    let paths = |files: &Files| -> Result<BTreeMap<PathBuf, (i64, SystemTime)>> {
        files
            .iter()
            .map(|f| {
                if !dirs.contains(&f.dir) || (!slot(&f.name) && !progress(&f.name)) {
                    return Err("The original save folder is unavailable. No changes made.".into());
                }
                Ok((f.dir.join(&f.name), (f.blob, f.modified)))
            })
            .collect()
    };
    let old = paths(before)?;
    let new = paths(target)?;
    let changed: Vec<_> = new.iter().filter(|(path, v)| old.get(*path) != Some(v)).collect();
    let parents: Vec<_> = changed.iter().filter_map(|(path, _)| path.parent()).collect();
    let (tx, names) = reserve_staged(db, &parents)?;
    let mut staged = vec![];
    for ((path, (id, modified)), name) in changed.into_iter().zip(&names) {
        let temp = stage_as(&dirs.files, Cursor::new(bytes(&tx, *id)?), name)?;
        // A drive that can't store its date still gets its saves back.
        let _ = temp.as_file().set_modified(*modified);
        let staged_modified = temp
            .as_file()
            .metadata()
            .and_then(|m| m.modified())
            .map_err(err)?;
        staged.push((path, *id, staged_modified, temp));
    }
    if !matching(&scan(&tx, dirs)?, before) {
        return Err("Saves changed during restore. Please retry.".into());
    }
    // Commit restore intent before replacing any file so a crash or error partway through
    // still protects files already replaced, while files not yet replaced don't match on disk.
    // `staged` rows stay recorded until the final commit so leftover cleanup keeps working.
    let at = serde_json::to_string(&SystemTime::now()).map_err(err)?;
    let mut intended = vec![];
    for (path, id, staged_modified, temp) in staged {
        if old.get(path) == Some(&(id, staged_modified)) {
            continue;
        }
        let path_str = path.to_str().ok_or("Unsupported save folder")?;
        let modified_json = serde_json::to_string(&staged_modified).map_err(err)?;
        tx.execute(
            "INSERT OR REPLACE INTO restored(path,blob,modified,at) VALUES(?,?,?,?)",
            params![path_str, id, &modified_json, &at],
        )
        .map_err(err)?;
        intended.push((path, id, staged_modified, modified_json, temp));
    }
    tx.commit().map_err(err)?;

    let tx = begin_unstage(db, &names)?;
    let mut dated = true;
    for (path, id, staged_modified, modified_json, temp) in intended {
        let file = persist(path, old.contains_key(path), temp)?;
        let actual_modified = file.metadata().and_then(|m| m.modified()).map_err(err)?;
        // Some drives only keep every other second.
        let wanted = new[path].1;
        let off = actual_modified.duration_since(wanted).unwrap_or_else(|e| e.duration());
        dated &= off <= std::time::Duration::from_secs(2);
        let path_str = path.to_str().ok_or("Unsupported save folder")?;
        let final_modified_json = if actual_modified == staged_modified {
            modified_json
        } else {
            let json = serde_json::to_string(&actual_modified).map_err(err)?;
            tx.execute(
                "INSERT OR REPLACE INTO restored(path,blob,modified,at) VALUES(?,?,?,?)",
                params![path_str, id, &json, &at],
            )
            .map_err(err)?;
            json
        };
        tx.execute(
            "DELETE FROM restored WHERE path=? AND NOT (blob=? AND modified=?)",
            params![path_str, id, &final_modified_json],
        )
        .map_err(err)?;
    }
    // Only retire slots after their complete pre-restore image has committed.
    for (path, (id, _)) in old {
        if !new.contains_key(&path) {
            if dirs.files.read(&path).map_err(err)? != bytes(&tx, id)? {
                return Err("A slot changed. Its new contents were kept.".into());
            }
            dirs.files.remove_file(&path).map_err(err)?;
            if let Some(path_str) = path.to_str() {
                tx.execute("DELETE FROM restored WHERE path=?", [path_str])
                    .map_err(err)?;
                tx.execute("INSERT OR REPLACE INTO removed(path,at) VALUES(?,?)", [path_str, &at])
                    .map_err(err)?;
            }
        }
    }
    tx.commit().map_err(err)?;
    Ok(dated)
}
/// The slot a copy went to, and whether all files got their own dates.
struct Outcome {
    selected: Option<String>,
    dated: bool,
}
fn restore(
    db: &mut Connection,
    dirs: &Folders,
    action: &str,
    id: i64,
    index: Option<usize>,
) -> Result<Outcome> {
    let tx = db.transaction().map_err(err)?;
    let before = scan(&tx, dirs)?;
    let mut selected = None;
    let mut desired = before.clone();
    let mut undo_id = None;
    let description;
    if action == "undo" {
        let (uid, source, raw): (i64, i64, String) = tx
            .query_row(
                "SELECT id,before_id,after_files FROM undo ORDER BY id DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(err)?;
        if !matching(&before, &serde_json::from_str(&raw).map_err(err)?) {
            return Err(
                "Saves have changed since this restore. Use History to recover a copy instead."
                    .into(),
            );
        }
        desired = read(&tx, source)?;
        undo_id = Some(uid);
        description = "undo".to_string();
    } else {
        let mut source = read(&tx, id)?;
        dirs.bring_up_to_date(&mut source);
        let reason: String = tx
            .query_row("SELECT reason FROM moments WHERE id=?", [id], |r| r.get(0))
            .map_err(err)?;
        if action != "copy" && reason.starts_with(DEVICE) {
            return Err("Choose an empty slot for a device copy.".into());
        }
        if action == "copy" {
            let file = source
                .get(index.ok_or("Choose a save")?)
                .filter(|f| slot(&f.name))
                .ok_or("Unknown save")?;
            let base = renpy::slot_id_from_filename(&file.name);
            let suffix = file.name.strip_prefix(&base).ok_or("Unsupported slot")?;
            if !matches!(suffix, "-LT1.save" | "_LT1.save" | ".save") {
                return Err("Unsupported save format".into());
            }
            let next = (0..9999)
                .map(|n| format!("{}-{}", n / 6 + 1, n % 6 + 1))
                .find(|s| {
                    !before
                        .iter()
                        .any(|f| renpy::slot_id_from_filename(&f.name) == *s)
                })
                .ok_or("No available slot")?;
            // Old build folders may be gone. Only use this installation’s live
            // mirrors, never a path supplied by the renderer or an old manifest.
            let targets: BTreeSet<_> = before
                .iter()
                .chain(source.iter().filter(|f| f.name == file.name))
                .filter(|f| dirs.contains(&f.dir))
                .map(|f| f.dir.clone())
                .collect();
            if targets.is_empty() {
                return Err("Open the game once to create its save folder.".into());
            }
            for dir in targets {
                desired.push(File {
                    dir,
                    name: format!("{next}{suffix}"),
                    // A new slot made now, not one put back where it was.
                    modified: SystemTime::now(),
                    ..file.clone()
                });
            }
            description = format!("copy to {next}");
            selected = Some(next);
        } else {
            // From before the game made any progress of its own, which then stays.
            let only_story = !source.iter().any(|f| f.name != STORY && progress(&f.name));
            let include = |f: &File| {
                if action == "progress" {
                    progress(&f.name) && (f.name == STORY || !only_story)
                } else {
                    slot(&f.name)
                }
            };
            if !source.iter().any(include) {
                return Err("No matching saves in that moment".into());
            }
            if before
                .iter()
                .filter(|f| include(f))
                .any(|f| !source.iter().any(|s| s.dir == f.dir))
            {
                return Err("The save folders changed. Copy an individual slot instead.".into());
            }
            desired.retain(|f| !include(f));
            desired.extend(source.into_iter().filter(include));
            description = if action == "progress" {
                "gallery and endings restore"
            } else {
                "session restore"
            }
            .to_string();
        }
    }
    desired.sort_by(|a, b| (&a.dir, &a.name).cmp(&(&b.dir, &b.name)));
    if matching(&before, &desired) && same_times(&before, &desired) {
        return Err("These saves already match.".into());
    }
    let safety = record(&tx, &before, &format!("Before {description}"))?;
    tx.commit().map_err(err)?;
    let dated = apply(db, dirs, &before, &desired).map_err(|e| {
        format!("{e} A safety copy is available in History. Check the live slots before continuing.")
    })?;
    let tx = db.transaction().map_err(err)?;
    let after = scan(&tx, dirs)?;
    if !matching(&after, &desired) {
        return Err("Restore verification failed. Your safety copy is in History.".into());
    }
    if let Some(uid) = undo_id {
        tx.execute("DELETE FROM undo WHERE id=?", [uid])
            .map_err(err)?;
    } else {
        tx.execute(
            "INSERT INTO undo(before_id,after_files,action) VALUES(?,?,?)",
            params![
                safety,
                serde_json::to_string(&after).map_err(err)?,
                description
            ],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(Outcome { selected, dated })
}
pub fn require_closed(game: &Game) -> Result<()> {
    if crate::cores::host::title_is_running(None, &game.path)
        || crate::PLAY_SESSIONS
            .lock()
            .map_err(err)?
            .as_ref()
            .is_some_and(|s| s.contains_key(&game.id))
    {
        return Err("Close the game first.".into());
    }

    Ok(())
}

pub fn restore_backup(game: &Game, ad: &Path, path: &Path) -> Result<()> {
    let _guard = LOCK.lock().map_err(err)?;
    require_closed(game)?;
    let mut db = database(game, ad)?;
    let dirs = folders(game, ad)?;
    remove_leftovers(&db, &dirs);
    let tx = db.transaction().map_err(err)?;
    let before = scan(&tx, &dirs)?;
    let name = &super::storage::backed_up_name(path)?;
    if !slot(name) && !progress(name) {
        return Err("Unsupported backup".into());
    }
    let own = places(game, ad);
    let save = own.origin_of(path)?;
    let safety = record(&tx, &before, "Before restoring a backup")?;
    tx.commit().map_err(err)?;
    let (files, dir) = (own.files, save.parent().ok_or("Save folder missing")?);
    files.create_dir_all(dir).map_err(err)?;
    let dir = files.real(dir).map_err(err)?;
    let backups = GameFiles::default().and(&super::game_backup_dir(ad, &game.id));
    let backup = backups.open(path).map_err(err)?;
    let (tx, names) = reserve(&db, &[&dir])?;
    stage_as(&files, backup, &names[0])?
        .persist(&dir.join(name))
        .map_err(err)?;
    tx.commit().map_err(err)?;
    let dirs = folders(game, ad)?;
    let tx = db.transaction().map_err(err)?;
    let after = scan(&tx, &dirs)?;
    if !matching(&before, &after) {
        tx.execute(
            "INSERT INTO undo(before_id,after_files,action) VALUES(?,?,'backup restore')",
            params![safety, serde_json::to_string(&after).map_err(err)?],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)
}
pub fn run(game: &Game, ad: &Path, action: &str, id: i64, index: Option<usize>) -> Result<Listing> {
    let _guard = LOCK.lock().map_err(err)?;
    let mut db = database(game, ad)?;
    let dirs = folders(game, ad)?;
    remove_leftovers(&db, &dirs);
    let done = match action {
        "list" => None,
        "pin" => {
            db.execute("UPDATE moments SET pinned=1-pinned WHERE id=?", [id])
                .map_err(err)?;
            None
        }
        "capture" => {
            capture(&mut db, &dirs, "Manual safety copy")?;
            None
        }
        "undo" | "copy" | "restore" | "progress" => {
            require_closed(game)?;
            Some(restore(&mut db, &dirs, action, id, index)?)
        }
        _ => return Err("Unknown history action".into()),
    };
    let mut result = list(&db, &dirs)?;
    if let Some(done) = done {
        result.selected = done.selected;
        result.notice = (!done.dated).then(|| "The saves are back, but this drive did not keep their dates. Continue may open another slot, so use the game’s Load screen.".into());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    impl From<Vec<PathBuf>> for Folders {
        fn from(dirs: Vec<PathBuf>) -> Self {
            let files = dirs.iter().fold(GameFiles::default(), |files, dir| files.and(dir));
            Self { places: Places::at("renpy", files.clone(), dirs.clone()), files, dirs }
        }
    }
    fn db() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        schema(&c).unwrap();
        c
    }
    #[test]
    #[cfg(unix)]
    fn follows_a_readers_link_but_never_one_a_game_could_plant() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        fs::create_dir_all(elsewhere.join("Game/game/saves")).unwrap();
        fs::write(elsewhere.join("Game/game/saves/1-1-LT1.save"), "A").unwrap();
        // The reader keeps their library on another disk, behind a link.
        let library = tmp.path().join("library");
        symlink(&elsewhere, &library).unwrap();
        let game: Game = serde_json::from_value(serde_json::json!({
            "id": "g", "title": "Game", "path": library.join("Game"), "engine": "renpy", "sandboxed": true,
            "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
        }))
        .unwrap();
        let ad = tmp.path().join("app-data");
        let saves = elsewhere.join("Game/game/saves");
        assert!(folders(&game, &ad).unwrap().contains(&saves.canonicalize().unwrap()));

        let private = tmp.path().join("private");
        fs::create_dir(&private).unwrap();
        fs::remove_dir_all(&saves).unwrap();
        symlink(&private, &saves).unwrap();
        let why = folders(&game, &ad).err().unwrap();
        assert!(why.contains("saves") && why.contains("real folder"), "{why}");
        // Turning the sandbox off doesn't make a link the game left behind trustworthy.
        let open = Game { sandboxed: false, ..game };
        assert!(folders(&open, &ad).is_err());
    }
    #[test]
    fn tells_two_different_copies_of_a_slot_apart() {
        let root = tempfile::tempdir().unwrap();
        let saves = root.path().join("saves");
        let dirs = Folders::from(vec![saves.clone(), saves.join("sync")]);
        fs::create_dir_all(saves.join("sync")).unwrap();
        let mut conn = db();
        let mut listed = |main: &str, sync: &str| {
            fs::write(saves.join("1-1-LT1.save"), main).unwrap();
            fs::write(saves.join("sync/1-1-LT1.save"), sync).unwrap();
            capture(&mut conn, &dirs, "Before play").unwrap();
            let mut slots: Vec<_> = list(&conn, &dirs).unwrap().moments[0].slots.iter().map(|s| (s.index, s.second_copy)).collect();
            slots.sort();
            slots.into_iter().map(|(_, second)| second).collect::<Vec<_>>()
        };
        assert_eq!(listed("A", "A"), [false]);
        assert_eq!(listed("restored", "A"), [false, true]);
    }

    #[test]
    fn restore_undo_and_conflicting_changes() {
        let root = tempfile::tempdir().unwrap();
        let dirs = Folders::from(vec![root.path().join("saves"), root.path().join("sync")]);
        let mut conn = db();
        for d in dirs.iter() {
            fs::create_dir(d).unwrap();
            fs::write(d.join("auto-1-LT1.save"), "A").unwrap();
            fs::write(d.join("persistent"), "A").unwrap();
        }
        capture(&mut conn, &dirs, "Before play").unwrap();
        capture(&mut conn, &dirs, "During play").unwrap();
        assert_eq!(list(&conn, &dirs).unwrap().moments.len(), 1);
        for d in dirs.iter() {
            fs::write(d.join("auto-1-LT1.save"), "B").unwrap();
            fs::write(d.join("persistent"), "B").unwrap();
            fs::write(d.join("1-1-LT1.save"), "manual").unwrap();
        }
        let idx = list(&conn, &dirs).unwrap().moments[0].slots[0].index;
        assert_eq!(
            restore(&mut conn, &dirs, "copy", 1, Some(idx))
                .unwrap()
                .selected.unwrap(),
            "1-2"
        );
        for d in dirs.iter() {
            assert_eq!(fs::read(d.join("1-2-LT1.save")).unwrap(), b"A");
        }
        restore(&mut conn, &dirs, "restore", 1, None).unwrap();
        for d in dirs.iter() {
            assert_eq!(fs::read(d.join("persistent")).unwrap(), b"B");
            assert!(!d.join("1-1-LT1.save").exists());
        }
        restore(&mut conn, &dirs, "undo", 0, None).unwrap();
        restore(&mut conn, &dirs, "undo", 0, None).unwrap();
        for d in dirs.iter() {
            assert_eq!(fs::read(d.join("1-1-LT1.save")).unwrap(), b"manual");
            assert!(!d.join("1-2-LT1.save").exists());
        }
        restore(&mut conn, &dirs, "progress", 1, None).unwrap();
        fs::write(dirs[0].join("1-1-LT1.save"), "newer").unwrap();
        assert!(restore(&mut conn, &dirs, "undo", 0, None).is_err());
        assert_eq!(fs::read(dirs[0].join("1-1-LT1.save")).unwrap(), b"newer");
    }

    #[test]
    fn partial_apply_keeps_restore_record_for_replaced_files_and_cleans_leftovers() {
        use std::time::{Duration, UNIX_EPOCH};
        let at = |ms: u64| UNIX_EPOCH + Duration::from_millis(1_790_000_000_000 + ms);
        let write = |path: &Path, data: &[u8], ms: u64| {
            fs::write(path, data).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(at(ms))
                .unwrap();
        };

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap().join("saves");
        let remote = root.path().canonicalize().unwrap().join("spark");
        fs::create_dir(&dir).unwrap();
        fs::create_dir(&remote).unwrap();
        let dirs = Folders::from(vec![dir.clone()]);
        let first = dir.join("1-1-LT1.save");
        let second = dir.join("2-1-LT1.save");
        let mut conn = db();

        write(&first, b"old1", 1_000);
        write(&second, b"old2", 2_000);
        capture(&mut conn, &dirs, "After you played").unwrap();
        let target = read(&conn, 1).unwrap();

        write(&first, b"new1", 90_000);
        write(&second, b"new2", 90_000);
        write(&remote.join("1-1-LT1.save"), b"new1", 90_000);
        write(&remote.join("2-1-LT1.save"), b"new2", 90_000);
        let before = scan(&conn, &dirs).unwrap();

        let mut step = 0usize;
        let mut leftover = None;
        let res = apply_with(&conn, &dirs, &before, &target, |path, exists, temp| {
            step += 1;
            if step == 1 {
                persist_file(path, exists, temp)
            } else {
                // Keep the staged file on disk to imitate a crash right before the 2nd persist.
                let kept = temp.path();
                std::mem::forget(temp);
                leftover = Some(kept);
                Err("simulated error after first replacement".into())
            }
        });
        assert!(res.is_err());

        // First file was replaced and must stay protected; second was not replaced and must not be.
        assert_eq!(fs::read(&first).unwrap(), b"old1");
        assert_eq!(fs::read(&second).unwrap(), b"new2");
        let restored = restored_from_db(&conn, &dirs.files).unwrap();
        assert!(restored.contains_key(&first), "replaced file lost its restore record");
        assert!(
            !restored.contains_key(&second),
            "unreplaced file should not be treated as restored"
        );

        // Sync must preserve the already-replaced file instead of overwriting it with the remote copy.
        super::super::spark_sync::sync_with_spark_after_restore(&GameFiles::default().and(&dir).and(&remote), &dir, &remote, &restored).unwrap();
        assert_eq!(fs::read(&first).unwrap(), b"old1");
        assert_eq!(fs::read(remote.join("1-1-LT1.save")).unwrap(), b"old1");
        assert_eq!(fs::read(&second).unwrap(), b"new2");

        // Leftover temp file from the interrupted restore must still be cleaned up.
        let leftover = leftover.unwrap();
        assert!(leftover.exists());
        remove_leftovers(&conn, &dirs);
        assert!(!leftover.exists(), "leftover staged temp file should be cleaned up");
        assert_eq!(fs::read(&first).unwrap(), b"old1");
        assert_eq!(fs::read(&second).unwrap(), b"new2");
    }

    #[test]
    fn partial_apply_preserves_prior_restore_record_for_unreplaced_file() {
        use std::time::{Duration, UNIX_EPOCH};
        let at = |ms: u64| UNIX_EPOCH + Duration::from_millis(1_790_000_000_000 + ms);
        let write = |path: &Path, data: &[u8], ms: u64| {
            fs::write(path, data).unwrap();
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(at(ms))
                .unwrap();
        };

        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap().join("saves");
        fs::create_dir(&dir).unwrap();
        let dirs = Folders::from(vec![dir.clone()]);
        let first = dir.join("1-1-LT1.save");
        let second = dir.join("2-1-LT1.save");
        let mut conn = db();

        write(&first, b"v1_a", 1_000);
        write(&second, b"v1_b", 2_000);
        capture(&mut conn, &dirs, "Moment 1").unwrap();
        let moment1 = read(&conn, 1).unwrap();

        write(&first, b"v2_a", 3_000);
        write(&second, b"v2_b", 4_000);
        capture(&mut conn, &dirs, "Moment 2").unwrap();
        let moment2 = read(&conn, 2).unwrap();

        // Restore moment 1 normally so both files have a valid restore record, then age that row.
        restore(&mut conn, &dirs, "restore", 1, None).unwrap();
        let earlier = at(50_000);
        let earlier_json = serde_json::to_string(&earlier).unwrap();
        conn.execute("UPDATE restored SET at = ?", [&earlier_json])
            .unwrap();
        assert_eq!(restored_from_db(&conn, &dirs.files).unwrap().get(&second), Some(&earlier));

        // Now start restoring moment 2, failing before replacing `second`.
        let mut step = 0usize;
        let res = apply_with(&conn, &dirs, &moment1, &moment2, |path, exists, temp| {
            step += 1;
            if step == 1 {
                persist_file(path, exists, temp)
            } else {
                Err("fail before second file".into())
            }
        });
        assert!(res.is_err());

        let restored = restored_from_db(&conn, &dirs.files).unwrap();
        assert!(restored.get(&first).copied().unwrap_or(UNIX_EPOCH) > earlier);
        assert_eq!(
            restored.get(&second),
            Some(&earlier),
            "unreplaced file should keep its earlier restore timestamp"
        );
    }
    /// The saves are back either way, but Continue and Ren'Py may then open another one.
    #[test]
    fn a_restore_says_when_a_drive_does_not_keep_the_dates() {
        let at = |ms: u64| std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_790_000_000_000 + ms);
        for kept in [true, false] {
            let root = tempfile::tempdir().unwrap();
            let dirs = Folders::from(vec![root.path().to_path_buf()]);
            let mut conn = db();
            let path = root.path().join("1-1-LT1.save");
            fs::write(&path, "A").unwrap();
            fs::File::options().write(true).open(&path).unwrap().set_modified(at(1_000)).unwrap();
            capture(&mut conn, &dirs, "Before play").unwrap();
            fs::write(&path, "B").unwrap();
            let (before, target) = (scan(&conn, &dirs).unwrap(), read(&conn, 1).unwrap());
            let dated = apply_with(&conn, &dirs, &before, &target, |path, exists, temp| {
                let file = persist_file(path, exists, temp)?;
                if !kept {
                    file.set_modified(at(9_000)).map_err(err)?;
                }
                Ok(file)
            });
            assert_eq!(dated, Ok(kept));
            assert_eq!(fs::read(&path).unwrap(), b"A");
        }
    }
    // Exercise actual Ren'Py output in a fresh scratch tree only. Never write to either input.
    #[test]
    #[ignore = "requires two save directories produced by a local Ren’Py runtime"]
    fn real_renpy_roundtrip() {
        let old = PathBuf::from(std::env::var_os("VNCOVE_OLD").unwrap());
        let recent = PathBuf::from(std::env::var_os("VNCOVE_NEW").unwrap());
        let root = tempfile::tempdir().unwrap();
        let dirs = Folders::from(vec![
            root.path().join("primary"),
            root.path().join("sync"),
            root.path().join("in-tree"),
        ]);
        let fill = |src: &Path| {
            for d in dirs.iter() {
                fs::create_dir_all(d).unwrap();
                for e in fs::read_dir(src).unwrap() {
                    let e = e.unwrap();
                    let n = e.file_name().into_string().unwrap();
                    if e.file_type().unwrap().is_file() && (slot(&n) || progress(&n)) {
                        fs::copy(e.path(), d.join(n)).unwrap();
                    }
                }
            }
        };
        let mut conn = db();
        fill(&old);
        capture(&mut conn, &dirs, "Before play").unwrap();
        let first = scan(&conn, &dirs).unwrap();
        let view = list(&conn, &dirs).unwrap();
        let items = &view.moments[0].slots;
        let single = items
            .iter()
            .find(|s| s.slot.starts_with("auto-"))
            .or_else(|| items.iter().find(|s| s.auto))
            .unwrap_or(&items[0]);
        fill(&recent);
        let target = restore(&mut conn, &dirs, "copy", 1, Some(single.index))
            .unwrap()
            .selected.unwrap();
        let after = scan(&conn, &dirs).unwrap();
        for d in dirs.iter() {
            let entry = after
                .iter()
                .find(|f| &f.dir == d && renpy::slot_id_from_filename(&f.name) == target)
                .unwrap();
            assert_eq!(entry.blob, first[single.index].blob);
        }
        println!(
            "{} original slots, copied {} to {target}, verified all three mirrors",
            items.len(),
            single.slot
        );
        let output = std::env::var_os("VNCOVE_TEST_OUTPUT").map(PathBuf::from);
        if let Some(out) = &output {
            fs::create_dir(out).unwrap();
        }
        let export = |name: &str| {
            if let Some(out) = &output {
                let destination = out.join(name);
                fs::create_dir(&destination).unwrap();
                for e in fs::read_dir(&dirs[0]).unwrap() {
                    let e = e.unwrap();
                    fs::copy(e.path(), destination.join(e.file_name())).unwrap();
                }
            }
        };
        export("copy");
        restore(&mut conn, &dirs, "undo", 0, None).unwrap();
        if !matching(&first, &scan(&conn, &dirs).unwrap()) {
            restore(&mut conn, &dirs, "restore", 1, None).unwrap();
            export("session");
            let current = scan(&conn, &dirs).unwrap();
            for f in first.iter().filter(|f| slot(&f.name)) {
                assert!(current
                    .iter()
                    .any(|x| x.dir == f.dir && x.name == f.name && x.blob == f.blob));
            }
            restore(&mut conn, &dirs, "undo", 0, None).unwrap();
            export("undo");
            let now = scan(&conn, &dirs).unwrap();
            if first.iter().any(|f| {
                progress(&f.name)
                    && !now
                        .iter()
                        .any(|x| x.name == f.name && x.dir == f.dir && x.blob == f.blob)
            }) {
                restore(&mut conn, &dirs, "progress", 1, None).unwrap();
                export("progress");
            }
        }
    }
}
