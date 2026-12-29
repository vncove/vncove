//! What an import adds to the library: a new title, or the game for a title that had only its saves.
//!
//! The reader can copy saves from Spark before the game itself is there. When that game is imported,
//! it takes the place of the empty title, so that reading time, notes and saves stay together. The
//! title only changes once all its saves are in the new folder. The old folder stays.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

use crate::db::{self, Game};
use crate::engine::Engine;
use crate::game_files::chosen;
use crate::saves::{self, spark_sync};
use crate::scanner::is_generic_title;
use crate::scanner::title_extract::{is_build_name, normalize_key};
use crate::{hold_title, installs, with_db, AppState};

/// Whether a game may become part of a title that has only its saves.
pub enum Join {
    /// If the name leaves no doubt.
    IfCertain,
    /// With this title, as the reader agreed.
    With(String),
    /// The reader wasn't asked, or said that it is another game.
    Never,
}

/// A game that is ready to be added.
pub struct Import {
    pub game: Game,
    /// VNCove has just unpacked it, so saves in it can only be the developer's.
    just_unpacked: bool,
    /// The VNDB entry that the reader chose for it.
    vndb_id: Option<String>,
    join: Join,
}

pub fn is_zip(source: &Path) -> bool {
    chosen::is_file(source) && source.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("zip"))
}

impl Import {
    /// `source` is what the reader chose: a ZIP, or a folder that may have been played in.
    pub fn new(game: Game, source: &Path, vndb_id: Option<String>, join: Join) -> Self {
        Self { game, just_unpacked: is_zip(source), vndb_id, join }
    }
}

#[derive(Debug)]
pub struct Added {
    pub game: Game,
    /// What to tell the reader about it.
    pub note: Option<String>,
    /// What went wrong once the game was added.
    pub warning: Option<String>,
}

/// Whether both are the same folder, however they are spelled and whatever links lead there.
fn same_folder(a: &Path, b: &Path) -> bool {
    a == b || matches!((chosen::real(a), chosen::real(b)), (Ok(a), Ok(b)) if a == b)
}

/// Refuse a folder that a title already has.
pub fn check_new_folder(folder: &Path, library: &[Game]) -> Result<(), String> {
    match library.iter().find(|game| same_folder(Path::new(&game.path), folder)) {
        Some(game) => Err(format!("This folder is already in your library, as “{}”.", game.title)),
        None => Ok(()),
    }
}

fn is_waiting(game: &Game) -> bool {
    game.missing_build && !spark_sync::is_game_installed(Path::new(&game.path))
}

/// Whether two VNDB entries are known, and differ.
fn differs(a: Option<&str>, b: Option<&str>) -> bool {
    let known = |id: Option<&str>| id.map(|id| id.trim().to_ascii_lowercase()).filter(|id| !id.is_empty());
    matches!((known(a), known(b)), (Some(a), Some(b)) if a != b)
}

/// The title that has only the saves of this game. The name has to settle it, by the same rules that
/// give a title its folder in Spark: no other title may go by it, it has to say more than “Game”, and
/// nothing that is known about the two may differ.
pub fn waiting_title<'a>(title: &str, engine: &str, vndb_id: Option<&str>, library: &'a [Game]) -> Option<&'a Game> {
    let says_nothing = |title: &str| {
        let key = normalize_key(title);
        key.is_empty() || key == "importedgame" || is_generic_title(title.trim()) || is_build_name(title.trim())
    };
    if says_nothing(title) {
        return None;
    }
    let mut same_name = library.iter().filter(|game| spark_sync::same_title(&game.title, title));
    let (Some(only), None) = (same_name.next(), same_name.next()) else { return None };
    let fits = is_waiting(only) && only.engine == engine && !says_nothing(&only.title) && !differs(vndb_id, only.vndb_id.as_deref());
    fits.then_some(only)
}

/// `waiting` with the game that has arrived. What the reader has just typed comes first, and what
/// the title already had stays. It keeps its name, which decides its folder in Spark.
fn with_game(waiting: &Game, game: &Game) -> Game {
    let mut all = waiting.clone();
    (all.path, all.managed_install, all.missing_build) = (game.path.clone(), game.managed_install, false);
    let prefer = |new: &Option<String>, old: &mut Option<String>| {
        if new.as_deref().is_some_and(|new| !new.trim().is_empty()) {
            old.clone_from(new);
        }
    };
    prefer(&game.version, &mut all.version);
    prefer(&game.developer, &mut all.developer);
    prefer(&game.itch_url, &mut all.itch_url);
    prefer(&game.patreon_url, &mut all.patreon_url);
    prefer(&game.pinned_runtime, &mut all.pinned_runtime);
    if game.dev_status != "unknown" {
        all.dev_status.clone_from(&game.dev_status);
    }
    prefer(&game.tweaks, &mut all.tweaks);
    all.cover_image = all.cover_image.or_else(|| game.cover_image.clone());
    // Each is off until the reader turns it on, here or for the title before.
    all.block_network |= game.block_network;
    all.override_annoyances |= game.override_annoyances;
    all.a11y_tts |= game.a11y_tts;
    all.a11y_fonts |= game.a11y_fonts;
    all.a11y_translate |= game.a11y_translate;
    all.auto_extract_art |= game.auto_extract_art;
    all.auto_extract_music |= game.auto_extract_music;
    let own_notes = all.notes.take().filter(|notes| !notes.trim().is_empty() && notes != spark_sync::ONLY_SAVES_NOTE);
    let notes: Vec<_> = own_notes.into_iter().chain(game.notes.clone()).collect();
    all.notes = (!notes.is_empty()).then(|| notes.join("\n\n"));
    all
}

/// `saves::carry_saves`, which a test can replace with one that fails.
type Carry = fn(&Path, &Path, &Engine, &Path, &str, bool) -> Result<usize, String>;

/// Copy every save of `waiting` to the game, and check that each is there. Gives what it takes to undo
/// that. If it fails, it is undone.
fn bring_saves(waiting: &Game, all: &Game, just_unpacked: bool, app_data: &Path, carry: Carry) -> Result<saves::Before, String> {
    let (from, to) = (Path::new(&waiting.path), Path::new(&all.path));
    if !chosen::is_dir(from) {
        return Err(format!("The folder with the saves is missing: {}", from.display()));
    }
    let engine = crate::engine_from_str(&all.engine);
    saves::history::protect(waiting, app_data, "Before adding the game")?;
    let before = saves::Before::note(from, to, &engine, app_data, &all.id)?;
    let bring = || {
        carry(from, to, &engine, app_data, &all.id, just_unpacked)?;
        saves::check_carried(from, to, &engine, app_data, &all.id)?;
        saves::history::follow_update(waiting, all, app_data)
    };
    match bring() {
        Ok(()) => Ok(before),
        Err(why) => Err(undo(&before, all, app_data, why)),
    }
}

/// Put back what the game's own folder had. If that fails too, say where the backups are.
fn undo(before: &saves::Before, all: &Game, app_data: &Path, why: String) -> String {
    match before.put_back() {
        Ok(()) => why,
        Err(e) => format!(
            "{why} Some saves in the game’s own folder, “{}”, have changed and couldn’t be put back ({e}). The versions from before are in “{}”.",
            all.path,
            saves::game_backup_dir(app_data, &all.id).display()
        ),
    }
}

/// The title as it is now becomes the game. It may have been changed while its saves were copied.
fn put_in_place(conn: &Connection, waiting: &Game, import: &Import) -> Result<Game, String> {
    let error = |e: rusqlite::Error| e.to_string();
    let tx = conn.unchecked_transaction().map_err(error)?;
    let now = db::get_game(&tx, &waiting.id).map_err(error)?.ok_or("The title was removed during the import.")?;
    if now.path != waiting.path || !now.missing_build || differs(import.vndb_id.as_deref(), now.vndb_id.as_deref()) {
        return Err(CHANGED.into());
    }
    let all = with_game(&now, &import.game);
    db::update_game(&tx, &all).map_err(error)?;
    installs::record_owner(&tx, &all)?;
    tx.commit().map_err(error)?;
    Ok(read_back(conn, all))
}

const CHANGED: &str = "The title changed during the import. Try again.";

/// The title as the library has it now. It is there, so not finding it must not look like a failed import.
fn read_back(conn: &Connection, game: Game) -> Game {
    db::get_game(conn, &game.id).ok().flatten().unwrap_or(game)
}

fn backups(app_data: &Path, id: &str) -> usize {
    saves::list_saves(&saves::game_backup_dir(app_data, id)).len()
}

/// Say which links stayed behind, and where.
fn left_behind(links: &[PathBuf]) -> String {
    let names: Vec<_> = links.iter().take(3).map(|link| format!("“{}”", link.display())).collect();
    let more = if links.len() > 3 { format!(" and {} more", links.len() - 3) } else { String::new() };
    format!(
        " These are links to other places, so VNCove didn’t copy them: {}{more}. If the game misses a save, copy the file that the link leads to.",
        names.join(", ")
    )
}

/// Add an import to the library. If that fails, the library and the game's folder are as they were.
pub async fn add(state: &AppState, app_data: &Path, import: Import) -> Result<Added, String> {
    add_with(state, app_data, import, saves::carry_saves).await
}

async fn add_with(state: &AppState, app_data: &Path, import: Import, carry: Carry) -> Result<Added, String> {
    enum Place {
        New(Box<Game>),
        Waiting(Box<Game>),
    }
    // One look at the library for both, so that importing a folder twice at once can't add it twice.
    let place = with_db(state, |conn| {
        let library = db::get_all_games(conn).map_err(|e| e.to_string())?;
        check_new_folder(Path::new(&import.game.path), &library)?;
        let (game, vndb_id) = (&import.game, import.vndb_id.as_deref());
        let waiting = match &import.join {
            Join::IfCertain => waiting_title(&game.title, &game.engine, vndb_id, &library),
            Join::With(id) => library.iter().find(|title| {
                title.id == *id && is_waiting(title) && title.engine == game.engine && !differs(vndb_id, title.vndb_id.as_deref())
            }),
            Join::Never => None,
        };
        if let Some(waiting) = waiting {
            return Ok(Place::Waiting(Box::new(waiting.clone())));
        }
        installs::add(conn, game)?;
        Ok(Place::New(Box::new(read_back(conn, game.clone()))))
    })?;
    let waiting = match place {
        Place::New(game) => return Ok(Added { game: *game, note: None, warning: None }),
        Place::Waiting(waiting) => waiting,
    };
    let _held = hold_title(app_data, &waiting.id).await?;
    // Now that nothing else can change its files.
    let waiting = with_db(state, |conn| db::get_game(conn, &waiting.id).map_err(|e| e.to_string()))?
        .filter(|now| now.missing_build && now.path == waiting.path)
        .ok_or(CHANGED)?;
    let all = with_game(&waiting, &import.game);
    let backed_up = backups(app_data, &waiting.id);
    let copy = {
        let (waiting, all, app_data, just_unpacked) = (waiting.clone(), all.clone(), app_data.to_path_buf(), import.just_unpacked);
        tokio::task::spawn_blocking(move || {
            let links = saves::linked_saves(Path::new(&waiting.path), &crate::engine_from_str(&all.engine), &app_data, &all.id)?;
            Ok::<_, String>((bring_saves(&waiting, &all, just_unpacked, &app_data, carry)?, links))
        })
    };
    let failed = |why: String| {
        format!(
            "The game wasn’t added, because its saves couldn’t be brought from “{}”, which is unchanged. {why}",
            waiting.title
        )
    };
    let (before, links) = copy.await.map_err(|e| e.to_string()).and_then(|done| done).map_err(failed)?;
    let game = with_db(state, |conn| put_in_place(conn, &waiting, &import))
        .map_err(|why| failed(undo(&before, &all, app_data, why)))?;

    let mut note = format!("Added the game to “{}”, together with the saves you already had.", game.title);
    if backups(app_data, &game.id) > backed_up {
        note += if import.just_unpacked {
            " Some saves were in both. Yours are in use, and both versions are in its backups."
        } else {
            " Some saves were in both. The newer ones are in use, and both versions are in its backups."
        };
    }
    if !links.is_empty() {
        note += &left_behind(&links);
    }
    let (game, warning) = match choose_sandbox(state, app_data, &game, import.game.sandboxed).await {
        Ok(game) => (game, None),
        Err(e) => (game, Some(format!("The game was added, but its sandbox setting stayed as it was. {e}"))),
    };
    Ok(Added { game, note: Some(note), warning })
}

/// The reader's choice for the import, which the title's saves have to follow. The caller holds the title.
async fn choose_sandbox(state: &AppState, app_data: &Path, game: &Game, sandboxed: bool) -> Result<Game, String> {
    if game.sandboxed == sandboxed {
        return Ok(game.clone());
    }
    let (title, ad) = (game.clone(), app_data.to_path_buf());
    let moved = tokio::task::spawn_blocking(move || crate::move_saves_for_sandbox(&ad, &title, sandboxed));
    moved.await.map_err(|e| e.to_string())??;
    with_db(state, |conn| crate::note_sandbox(conn, &game.id, sandboxed))
}

/// Delete the copy that a failed import made. The files it was made from are the reader's and stay.
pub fn discard_copy(game: &Game, library: Option<PathBuf>, app_data: &Path) {
    if game.managed_install {
        if let Err(e) = saves::remove_managed_install(Path::new(&game.path), library.as_deref(), app_data) {
            eprintln!("Couldn’t delete the copy of a failed import: {e}");
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "these are the test’s own files")]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Mutex;
    use std::time::{Duration, SystemTime};

    struct Lab {
        _temp: tempfile::TempDir,
        dir: PathBuf,
        ad: PathBuf,
        state: AppState,
    }

    fn put(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(path: &Path) -> String {
        fs::read_to_string(path).unwrap_or_else(|_| "missing".into())
    }

    fn date(path: &Path, age: u64) {
        let date = SystemTime::now() - Duration::from_secs(age);
        fs::File::options().write(true).open(path).unwrap().set_modified(date).unwrap();
    }

    impl Lab {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let dir = temp.path().canonicalize().unwrap();
            let ad = dir.join("app-data");
            fs::create_dir_all(&ad).unwrap();
            let state = AppState { db: Mutex::new(Some(db::init_db(&ad).unwrap())) };
            Self { _temp: temp, dir, ad, state }
        }

        /// A title in the library with these files in its folder.
        fn title(&self, id: &str, title: &str, files: &[(&str, &str)]) -> Game {
            let folder = self.dir.join("library").join(id);
            fs::create_dir_all(&folder).unwrap();
            files.iter().for_each(|(file, text)| put(&folder.join(file), text));
            let mut game = self.game(id, title, &folder);
            game.missing_build = !spark_sync::is_game_installed(&folder);
            with_db(&self.state, |conn| installs::add(conn, &game)).unwrap();
            game
        }

        fn game(&self, id: &str, title: &str, folder: &Path) -> Game {
            let options = crate::GameFeatureOptions::default();
            let game = crate::new_game_from_import(folder, Some(title.into()), Some(crate::Engine::RenPy), &options).unwrap();
            Game { id: id.into(), ..game }
        }

        /// A build of a game that isn't in the library yet.
        fn build(&self, name: &str, files: &[(&str, &str)]) -> PathBuf {
            let folder = self.dir.join("downloads").join(name);
            put(&folder.join("game/script.rpyc"), "script");
            files.iter().for_each(|(file, text)| put(&folder.join(file), text));
            folder
        }

        fn import(&self, title: &str, folder: &Path) -> Import {
            let game = self.game(&uuid::Uuid::new_v4().to_string(), title, folder);
            Import { game, just_unpacked: false, vndb_id: None, join: Join::IfCertain }
        }

        async fn add(&self, import: Import) -> Result<Added, String> {
            add(&self.state, &self.ad, import).await
        }

        fn library(&self) -> Vec<Game> {
            let mut games = with_db(&self.state, |conn| db::get_all_games(conn).map_err(|e| e.to_string())).unwrap();
            games.sort_by(|a, b| a.id.cmp(&b.id));
            games
        }

        fn backups(&self, id: &str) -> Vec<String> {
            let kept = saves::list_saves(&saves::game_backup_dir(&self.ad, id));
            let mut kept: Vec<_> = kept.iter().map(|save| read(Path::new(&save.path))).collect();
            kept.sort();
            kept
        }
    }

    const SAVES: [(&str, &str); 4] = [
        ("game/saves/1-1-LT1.save", "first"),
        ("game/saves/2-1-LT1.save", "second"),
        ("game/saves/persistent", "endings"),
        ("game/saves/sync/deep/1-1-LT1.save", "nested"),
    ];

    #[tokio::test]
    async fn a_game_joins_the_title_that_has_its_saves() {
        let lab = Lab::new();
        let old = lab.title("saves", "Song of the Tides", &SAVES);
        let kept = Game {
            notes: Some("My own words".into()),
            play_time_secs: 5400,
            status: "reading".into(),
            itch_url: Some("https://studio.itch.io/tides".into()),
            ..old.clone()
        };
        with_db(&lab.state, |conn| db::update_game(conn, &kept).map_err(|e| e.to_string())).unwrap();
        date(&Path::new(&old.path).join(SAVES[0].0), 9000);
        // What a sandboxed title saved, its private copy and its routes go by its ID.
        let sandboxed = lab.ad.join("sandboxes/saves/home/1-1-LT1.save");
        let copied = lab.ad.join("copies/saves/files/game/characters/a.chr");
        put(&sandboxed, "sandboxed");
        put(&copied, "story");
        let count_routes = "SELECT COUNT(*) FROM game_routes WHERE game_id = 'saves'";
        with_db(&lab.state, |conn| {
            conn.execute("INSERT INTO game_routes (id, game_id, route_name) VALUES ('r', 'saves', 'Harbor')", [])
                .map_err(|e| e.to_string())
        })
        .unwrap();

        let build = lab.build("tides-1.0", &[]);
        let added = lab.add(lab.import("SongOfTheTides", &build)).await.unwrap();

        let library = lab.library();
        assert_eq!(library.len(), 1);
        let now = &library[0];
        assert_eq!((now.id.as_str(), now.title.as_str()), ("saves", "Song of the Tides"));
        assert_eq!((Path::new(&now.path), now.missing_build), (build.as_path(), false));
        assert_eq!((now.play_time_secs, now.status.as_str()), (5400, "reading"));
        assert_eq!((now.notes.as_deref(), &now.itch_url), (Some("My own words"), &kept.itch_url));
        for (save, text) in SAVES {
            assert_eq!(read(&build.join(save)), text, "{save}");
            assert_eq!(read(&Path::new(&old.path).join(save)), text, "the old {save}");
        }
        let dated = |folder: &Path| fs::metadata(folder.join(SAVES[0].0)).unwrap().modified().unwrap();
        assert_eq!(dated(&build), dated(Path::new(&old.path)));
        assert_eq!((read(&sandboxed), read(&copied)), ("sandboxed".into(), "story".into()));
        let routes = with_db(&lab.state, |conn| conn.query_row(count_routes, [], |row| row.get::<_, i64>(0)).map_err(|e| e.to_string()));
        assert_eq!(routes, Ok(1));
        assert!(added.note.unwrap().ends_with("the saves you already had."));
        assert_eq!(lab.backups("saves"), [""; 0]);
    }

    /// VNCove's own note says to download the game, which is there now.
    #[tokio::test]
    async fn vncoves_note_about_the_missing_game_goes() {
        let lab = Lab::new();
        let old = lab.title("saves", "Paper Boat", &SAVES);
        let noted = Game { notes: Some(spark_sync::ONLY_SAVES_NOTE.into()), ..old };
        with_db(&lab.state, |conn| db::update_game(conn, &noted).map_err(|e| e.to_string())).unwrap();
        let mut import = lab.import("Paper Boat", &lab.build("boat", &[]));
        import.game.notes = Some("Typed just now".into());
        assert_eq!(lab.add(import).await.unwrap().game.notes.as_deref(), Some("Typed just now"));
    }

    /// A Mac app has its saves deeper inside.
    #[tokio::test]
    async fn saves_go_where_the_new_build_looks_for_them() {
        let lab = Lab::new();
        lab.title("saves", "Paper Boat", &SAVES);
        let build = lab.dir.join("downloads/boat-mac");
        let inside = build.join("PaperBoat.app/Contents/Resources/autorun");
        put(&inside.join("game/script.rpyc"), "script");
        put(&inside.join("renpy/common/a.rpyc"), "engine");
        put(&build.join("PaperBoat.app/Contents/MacOS/PaperBoat"), "program");
        lab.add(lab.import("Paper Boat", &build)).await.unwrap();
        assert_eq!(read(&inside.join(SAVES[0].0)), "first");
    }

    #[tokio::test]
    async fn two_versions_of_a_slot_are_both_kept() {
        // Whose is in use: the newer one, or the reader's if VNCove has just unpacked the other.
        for (just_unpacked, readers_age, in_use) in [(false, 9000, "theirs"), (false, 10, "first"), (true, 9000, "first")] {
            let lab = Lab::new();
            let old = lab.title("saves", "Paper Boat", &SAVES);
            date(&Path::new(&old.path).join(SAVES[0].0), readers_age);
            let build = lab.build("boat", &[(SAVES[0].0, "theirs"), (SAVES[1].0, "second")]);
            date(&build.join(SAVES[0].0), 5000);
            let import = Import { just_unpacked, ..lab.import("Paper Boat", &build) };
            let added = lab.add(import).await.unwrap();
            assert_eq!(read(&build.join(SAVES[0].0)), in_use);
            assert_eq!(read(&Path::new(&old.path).join(SAVES[0].0)), "first");
            // The slot that is the same in both needs no backup.
            assert_eq!(lab.backups("saves"), ["first", "theirs"]);
            assert!(added.note.unwrap().contains("both versions are in its backups"));
        }
    }

    #[tokio::test]
    async fn a_copy_that_fails_halfway_changes_nothing_and_can_be_repeated() {
        let lab = Lab::new();
        lab.title("saves", "Paper Boat", &SAVES);
        let before = lab.library();
        let build = lab.build("boat", &[]);
        // Something is in the way of one of the saves.
        let in_the_way = build.join(SAVES[1].0);
        fs::create_dir_all(in_the_way.join("folder")).unwrap();

        let error = lab.add(lab.import("Paper Boat", &build)).await.unwrap_err();
        assert!(error.contains("saves couldn’t be brought from “Paper Boat”, which is unchanged"), "{error}");
        let json = |games: &[Game]| serde_json::to_value(games).unwrap();
        assert_eq!(json(&lab.library()), json(&before));
        for (save, text) in SAVES {
            assert_eq!(read(&Path::new(&before[0].path).join(save)), text, "{save}");
        }

        fs::remove_dir_all(&in_the_way).unwrap();
        lab.add(lab.import("Paper Boat", &build)).await.unwrap();
        assert_eq!(lab.library().len(), 1);
        for (save, text) in SAVES {
            assert_eq!(read(&build.join(save)), text, "{save}");
        }
    }

    /// Its folder may be on a drive that isn't connected.
    #[tokio::test]
    async fn saves_that_are_out_of_reach_are_not_given_up() {
        let lab = Lab::new();
        let old = lab.title("saves", "Paper Boat", &SAVES);
        let away = lab.dir.join("elsewhere");
        fs::rename(&old.path, &away).unwrap();
        let build = lab.build("boat", &[]);
        let error = lab.add(lab.import("Paper Boat", &build)).await.unwrap_err();
        assert!(error.contains("The folder with the saves is missing"), "{error}");
        assert_eq!(lab.library()[0].path, old.path);
    }

    #[tokio::test]
    async fn the_check_after_copying_finds_what_is_missing() {
        let lab = Lab::new();
        let old = lab.title("saves", "Paper Boat", &SAVES);
        let build = lab.build("boat", &[(SAVES[0].0, "first"), (SAVES[1].0, "something else")]);
        let check = || saves::check_carried(Path::new(&old.path), &build, &crate::Engine::RenPy, &lab.ad, "saves");
        assert!(check().is_err());
        saves::carry_saves(Path::new(&old.path), &build, &crate::Engine::RenPy, &lab.ad, "saves", false).unwrap();
        assert_eq!(check(), Ok(()));
    }

    #[tokio::test]
    async fn a_name_that_does_not_settle_it_joins_nothing() {
        type Change = fn(&mut Import);
        type Titles<'a> = Vec<(&'a str, &'a str, &'a [(&'a str, &'a str)])>;
        let saves = || vec![("saves", "Paper Boat", &SAVES[..])];
        let installed = [("game/script.rpyc", "script")];
        let cases: [(&str, Titles, Change); 9] = [
            ("two with saves", vec![("saves", "Paper Boat", &SAVES[..]), ("saves 2", "PaperBoat", &SAVES[..])], |_| {}),
            ("one is installed", vec![("saves", "Paper Boat", &SAVES[..]), ("whole", "paper boat", &installed[..])], |_| {}),
            ("another engine", saves(), |import| import.game.engine = "unity".into()),
            ("another VNDB entry", saves(), |import| import.vndb_id = Some("v900002".into())),
            ("the reader says so", saves(), |import| import.join = Join::Never),
            ("a sign", saves(), |import| import.game.title = "Paper Boat+".into()),
            ("only “Game”", vec![("saves", "Game", &SAVES[..])], |import| import.game.title = "Game".into()),
            ("not the title agreed to", saves(), |import| import.join = Join::With("gone".into())),
            ("another name", saves(), |import| import.game.title = "Paper Boats".into()),
        ];
        for (case, titles, change) in cases {
            let lab = Lab::new();
            for (id, title, files) in &titles {
                let game = Game { vndb_id: Some("v900001".into()), ..lab.title(id, title, files) };
                with_db(&lab.state, |conn| db::update_game(conn, &game).map_err(|e| e.to_string())).unwrap();
            }
            let before = lab.library();
            let build = lab.build("boat", &[]);
            let mut import = lab.import("Paper Boat", &build);
            change(&mut import);
            let added = lab.add(import).await.unwrap();
            assert_eq!(added.note, None, "{case}");
            assert_eq!(lab.library().len(), before.len() + 1, "{case}");
            for game in before {
                let now = lab.library().into_iter().find(|now| now.id == game.id).unwrap();
                assert_eq!((now.path, now.missing_build), (game.path, game.missing_build), "{case}");
            }
            assert!(!build.join("game/saves").exists(), "{case}");
        }
    }

    /// Without a letter or digit, every such name would look the same.
    #[tokio::test]
    async fn titles_of_signs_only_are_not_the_same() {
        let lab = Lab::new();
        lab.title("saves", "!!!", &SAVES);
        lab.add(lab.import("???", &lab.build("signs", &[]))).await.unwrap();
        assert_eq!(lab.library().len(), 2);
    }

    /// A game on a drive that isn't connected has no files either, but it isn't one with only saves.
    #[tokio::test]
    async fn an_installed_title_that_is_out_of_reach_stays_as_it_is() {
        let lab = Lab::new();
        let old = lab.title("whole", "Paper Boat", &[("game/script.rpyc", "script")]);
        fs::rename(&old.path, lab.dir.join("elsewhere")).unwrap();
        lab.add(lab.import("Paper Boat", &lab.build("boat", &[]))).await.unwrap();
        let library = lab.library();
        assert_eq!(library.len(), 2);
        assert_eq!(library.iter().find(|game| game.id == "whole").unwrap().path, old.path);
    }

    #[tokio::test]
    async fn a_folder_is_added_only_once_however_it_is_spelled() {
        let lab = Lab::new();
        let build = lab.build("Boat", &[]);
        // Twice at the same time.
        let (one, two) = tokio::join!(lab.add(lab.import("Paper Boat", &build)), lab.add(lab.import("Paper Boat", &build)));
        assert!(one.is_ok() != two.is_ok());

        let mut spellings = vec![build.clone(), build.join(""), build.join("."), build.join("game/..")];
        let other_case = build.with_file_name("bOAT");
        if other_case.exists() {
            spellings.push(other_case);
        }
        #[cfg(unix)]
        {
            let link = lab.dir.join("link");
            std::os::unix::fs::symlink(&build, &link).unwrap();
            spellings.push(link);
        }
        for folder in spellings {
            let import = Import { join: Join::Never, ..lab.import("Another name", &folder) };
            let error = lab.add(import).await.unwrap_err();
            assert_eq!(error, "This folder is already in your library, as “Paper Boat”.", "{}", folder.display());
        }
        assert_eq!(lab.library().len(), 1);
        // The next game in a batch isn't affected.
        lab.add(lab.import("Lantern", &lab.build("Lantern", &[]))).await.unwrap();
        assert_eq!(lab.library().len(), 2);
    }

    #[test]
    fn a_failed_import_leaves_no_copy_but_the_readers_own_files() {
        let lab = Lab::new();
        let library = lab.dir.join("library");
        let copy = library.join("wrapper/boat");
        put(&copy.join("game/script.rpyc"), "script");
        let copied = Game { managed_install: true, ..lab.game("a", "Paper Boat", &copy) };
        discard_copy(&copied, Some(library.clone()), &lab.ad);
        assert!(!copy.exists() && library.exists());

        let own = lab.build("boat", &[]);
        discard_copy(&lab.game("b", "Paper Boat", &own), Some(library.clone()), &lab.ad);
        // Even if it were marked as a copy, it isn't in the library.
        discard_copy(&Game { managed_install: true, ..lab.game("c", "Paper Boat", &own) }, Some(library), &lab.ad);
        assert!(own.join("game/script.rpyc").exists());
    }

    fn folder_as_it_is(folder: &Path) -> Vec<(PathBuf, Option<(String, SystemTime)>)> {
        let mut all: Vec<_> = walkdir::WalkDir::new(folder)
            .into_iter()
            .map(|entry| {
                let path = entry.unwrap().into_path();
                let file = path.is_file().then(|| (read(&path), fs::metadata(&path).unwrap().modified().unwrap()));
                (path, file)
            })
            .collect();
        all.sort_by(|a, b| a.0.cmp(&b.0));
        all
    }

    /// Change the title while its saves are copied, as another window could.
    fn meanwhile(ad: &Path, change: impl FnOnce(&mut Game)) {
        let conn = db::init_db(ad).unwrap();
        let mut game = db::get_game(&conn, "saves").unwrap().unwrap();
        change(&mut game);
        db::update_game(&conn, &game).unwrap();
    }

    /// The game may be in a folder of the reader's own, and only linked to.
    #[tokio::test]
    async fn a_failed_join_leaves_the_games_own_folder_as_it_was() {
        let loses_one: Carry = |old, new, engine, ad, id, unpacked| {
            let count = saves::carry_saves(old, new, engine, ad, id, unpacked)?;
            fs::remove_file(new.join(SAVES[1].0)).unwrap();
            Ok(count)
        };
        let stops: Carry = |old, new, engine, ad, id, unpacked| {
            saves::carry_saves(old, new, engine, ad, id, unpacked)?;
            Err("The disk is full.".into())
        };
        let moves: Carry = |old, new, engine, ad, id, unpacked| {
            meanwhile(ad, |game| game.path = "/elsewhere".into());
            saves::carry_saves(old, new, engine, ad, id, unpacked)
        };
        let arrives: Carry = |old, new, engine, ad, id, unpacked| {
            meanwhile(ad, |game| game.missing_build = false);
            saves::carry_saves(old, new, engine, ad, id, unpacked)
        };
        for (carry, why) in [(loses_one, "didn’t arrive"), (stops, "The disk is full."), (moves, CHANGED), (arrives, CHANGED)] {
            for own in [&[][..], &[(SAVES[0].0, "older here"), (SAVES[2].0, "endings"), ("game/saves/9-9-LT1.save", "only here")]] {
                let lab = Lab::new();
                let old = lab.title("saves", "Paper Boat", &SAVES);
                let build = lab.build("boat", own);
                own.iter().for_each(|(file, _)| date(&build.join(file), 9000));
                let before = (folder_as_it_is(&build), folder_as_it_is(Path::new(&old.path)));

                let error = add_with(&lab.state, &lab.ad, lab.import("Paper Boat", &build), carry).await.unwrap_err();
                assert!(error.contains(why) && !error.contains("couldn’t be put back"), "{error}");
                assert_eq!((folder_as_it_is(&build), folder_as_it_is(Path::new(&old.path))), before, "{why}");
                let library = lab.library();
                assert_eq!((library.len(), library[0].path == build.to_string_lossy()), (1, false), "{why}");
            }
        }
    }

    #[tokio::test]
    async fn a_folder_that_cannot_be_put_back_is_named_with_its_backups() {
        let blocks: Carry = |old, new, engine, ad, id, unpacked| {
            saves::carry_saves(old, new, engine, ad, id, unpacked)?;
            // The copies of what was there are gone.
            for copy in fs::read_dir(ad.join("downloads")).unwrap() {
                fs::remove_dir_all(copy.unwrap().path()).unwrap();
            }
            Err("The disk is full.".into())
        };
        let lab = Lab::new();
        lab.title("saves", "Paper Boat", &SAVES);
        let build = lab.build("boat", &[(SAVES[0].0, "older here")]);
        date(&build.join(SAVES[0].0), 9000);
        let error = add_with(&lab.state, &lab.ad, lab.import("Paper Boat", &build), blocks).await.unwrap_err();
        for part in ["The disk is full.", "couldn’t be put back", &*build.to_string_lossy(), &*saves::game_backup_dir(&lab.ad, "saves").to_string_lossy()] {
            assert!(error.contains(part), "{part}: {error}");
        }
        assert_eq!(lab.backups("saves"), ["first", "older here"]);
    }

    #[tokio::test]
    async fn what_changes_in_the_title_while_its_saves_are_copied_stays() {
        let linked: Carry = |old, new, engine, ad, id, unpacked| {
            meanwhile(ad, |game| {
                game.vndb_id = Some("v900001".into());
                game.vndb_description = Some("From VNDB".into());
                game.cover_image = Some("/covers/late.jpg".into());
            });
            saves::carry_saves(old, new, engine, ad, id, unpacked)
        };
        let lab = Lab::new();
        lab.title("saves", "Paper Boat", &SAVES);
        let game = add_with(&lab.state, &lab.ad, lab.import("Paper Boat", &lab.build("boat", &[])), linked).await.unwrap().game;
        assert_eq!((game.vndb_id.as_deref(), game.missing_build), (Some("v900001"), false));
        assert_eq!((game.vndb_description.as_deref(), game.cover_image.as_deref()), (Some("From VNDB"), Some("/covers/late.jpg")));
        // Unless the reader chose another entry for the game.
        let lab = Lab::new();
        lab.title("saves", "Paper Boat", &SAVES);
        let import = Import { vndb_id: Some("v900002".into()), ..lab.import("Paper Boat", &lab.build("boat", &[])) };
        assert!(add_with(&lab.state, &lab.ad, import, linked).await.unwrap_err().contains(CHANGED));
    }

    /// Another window can finish with the title first.
    #[tokio::test]
    async fn the_title_is_looked_at_again_once_nothing_else_uses_it() {
        let lab = Lab::new();
        lab.title("saves", "Paper Boat", &SAVES);
        let build = lab.build("boat", &[]);
        let held = hold_title(&lab.ad, "saves").await.unwrap();
        let never: Carry = |_, _, _, _, _, _| panic!("nothing may be copied");
        let add = add_with(&lab.state, &lab.ad, lab.import("Paper Boat", &build), never);
        let other = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            meanwhile(&lab.ad, |game| game.missing_build = false);
            drop(held);
        };
        let (added, ()) = tokio::join!(add, other);
        assert_eq!(added.unwrap_err(), CHANGED);
    }

    #[tokio::test]
    async fn history_keeps_the_saves_from_before_and_what_was_restored() {
        let lab = Lab::new();
        let old = lab.title("saves", "Paper Boat", &SAVES);
        let restored = Path::new(&old.path).join(SAVES[0].0);
        saves::history::note_restored(&old, &lab.ad, &[(restored, SystemTime::now())].into_iter().collect()).unwrap();
        let build = lab.build("boat", &[]);
        let now = lab.add(lab.import("Paper Boat", &build)).await.unwrap().game;

        let known: Vec<_> = saves::history::restored(&now, &lab.ad).unwrap().into_keys().collect();
        assert_eq!(known, [build.join(SAVES[0].0)]);
        let history = serde_json::to_string(&saves::history::run(&now, &lab.ad, "list", 0, None).unwrap()).unwrap();
        assert!(history.contains("Before adding the game"), "{history}");
    }

    #[test]
    fn only_a_zip_was_just_unpacked() {
        let lab = Lab::new();
        let (zip, folder) = (lab.dir.join("Boat.ZIP"), lab.dir.join("folder.zip"));
        put(&zip, "zip");
        fs::create_dir_all(&folder).unwrap();
        let import = |source: &Path| Import::new(lab.game("a", "Paper Boat", &lab.dir), source, None, Join::Never);
        assert!(import(&zip).just_unpacked);
        assert!(!import(&folder).just_unpacked && !import(&lab.dir).just_unpacked);
    }

    #[tokio::test]
    async fn what_the_reader_chose_for_the_import_counts() {
        let lab = Lab::new();
        let old = lab.title("saves", "Paper Boat", &SAVES);
        let open = Game { block_network: false, a11y_fonts: true, sandboxed: false, tweaks: Some("{}".into()), ..old };
        with_db(&lab.state, |conn| db::update_game(conn, &open).map_err(|e| e.to_string())).unwrap();
        let mut import = lab.import("Paper Boat", &lab.build("boat", &[]));
        (import.game.block_network, import.game.override_annoyances, import.game.a11y_tts) = (true, true, true);
        (import.game.sandboxed, import.game.tweaks) = (true, Some("{\"a\":1}".into()));
        let added = lab.add(import).await.unwrap();
        assert_eq!(added.warning, None);
        let game = &lab.library()[0];
        assert!(game.block_network && game.override_annoyances && game.a11y_tts && game.sandboxed);
        assert_eq!(game.tweaks.as_deref(), Some("{\"a\":1}"));
        // This was the reader's choice before.
        assert!(game.a11y_fonts);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn linked_saves_that_stay_behind_are_named() {
        let lab = Lab::new();
        let old = lab.title("saves", "Paper Boat", &SAVES);
        put(&lab.dir.join("other/3-1-LT1.save"), "linked");
        let link = Path::new(&old.path).join("game/saves/3-1-LT1.save");
        std::os::unix::fs::symlink(lab.dir.join("other/3-1-LT1.save"), &link).unwrap();
        let build = lab.build("boat", &[]);
        let note = lab.add(lab.import("Paper Boat", &build)).await.unwrap().note.unwrap();
        assert!(note.contains(&*link.to_string_lossy()) && note.contains("didn’t copy"), "{note}");
        assert!(!build.join("game/saves/3-1-LT1.save").exists());
    }

    /// The names can differ if the reader has seen the title and agreed.
    #[tokio::test]
    async fn a_batch_joins_only_the_title_the_reader_agreed_to() {
        for (join, titles) in [(Join::With("saves".into()), 1), (Join::Never, 2)] {
            let lab = Lab::new();
            lab.title("saves", "Paper Boat", &SAVES);
            let import = Import { join, ..lab.import("Boat of Paper", &lab.build("boat", &[])) };
            lab.add(import).await.unwrap();
            assert_eq!(lab.library().len(), titles);
        }
    }
}
