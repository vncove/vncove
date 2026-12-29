//! Which folders of a title Ren'Py runs scripts from.
//!
//! In every version from 7.3.5 to 8.5.3, on every system, the program runs the `.py` file with its
//! own name, or `main.py`. That file's name up to the first dot decides the game's folder. The first
//! of these beside it that exists is used, and never one called `renpy`:
//! 1. the name itself, and then what follows each space or underscore in it,
//! 2. `game`, `data` and `launcher/game`,
//! 3. the folder of the file itself.
//!
//! A runtime of the reader's is called `renpy`, so it starts with the second step.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::project;
use crate::cores::host;
use crate::game_files::GameFiles;

/// How often the drive is asked for a folder that no list names. A real title needs some ten.
const MOST_QUESTIONS: usize = 100_000;

#[derive(Debug, Default)]
pub struct ScriptFolders {
    /// By their own names, as a list of the folder above gives them.
    pub folders: FolderSet,
    /// More of them, which also hold the program, so that Ren'Py's own scripts and logs are there too.
    /// The same folder can be in both, for another program.
    pub with_program: FolderSet,
    /// Ren'Py itself lies beside a program here.
    pub has_renpy: bool,
    /// False if there were too many names to look for.
    pub is_whole: bool,
}

/// Folders to look one up in. A title can have thousands of them and of scripts, so nothing may go
/// through all of them for each script: a test counts every look at one.
#[derive(Debug, Default)]
pub struct FolderSet(HashSet<PathBuf>);

impl FolderSet {
    pub fn contains(&self, folder: &Path) -> bool {
        crate::steps::count();
        self.0.contains(folder)
    }

    pub fn iter(&self) -> impl Iterator<Item = &PathBuf> {
        self.0.iter().inspect(|_| crate::steps::count())
    }

    fn insert(&mut self, folder: PathBuf) {
        self.0.insert(folder);
    }
}

/// Every folder of a title that Ren'Py could run scripts from. Which one it is can depend on the
/// system and on how the title is started.
pub fn script_folders(title: &Path) -> ScriptFolders {
    let search = Search { files: GameFiles::title(title), title, questions: Cell::new(MOST_QUESTIONS) };
    let mut found = ScriptFolders::default();

    let start = search.place(title.to_path_buf());
    let games = project::game_folders(title);
    if games.is_empty() {
        found.add(&start, search.first(&start, &["data", "launcher/game"]));
    }
    for above in games.iter().filter_map(|game| game.parent()) {
        let above = search.place(search.own_name(above.to_path_buf()));
        found.folders.0.extend(search.folder(&above, "game").unwrap_or_default());
    }

    // A build in a folder of the title's. Others have Python files too, such as Ren'Py itself.
    let inner = search.files.items(title).into_iter().filter(|item| item.is_dir()).map(|item| search.place(item.path()));
    let mut places: Vec<Place> = inner.filter(|place| place.has("renpy") || place.has("lib")).collect();
    for app in host::find_app_bundles(title) {
        let inside = |way: &str| search.place(search.own_name(app.join("Contents").join(way)));
        places.extend([inside("Resources/autorun"), inside("Resources")]);
        places.extend(app.parent().filter(|above| above.starts_with(title)).map(|above| search.place(above.to_path_buf())));
        // The program looks beside itself first.
        found.add_programs(&search, &inside("MacOS"), true);
    }
    let mut seen = HashSet::new();
    for place in std::iter::once(start).chain(places).filter(|place| seen.insert(place.path.clone())) {
        found.add_programs(&search, &place, false);
        for lib in search.folder(&place, "lib").unwrap_or_default() {
            for item in search.files.items(&lib).iter().filter(|item| item.is_dir()) {
                found.add_programs(&search, &search.place(item.path()), true);
            }
        }
    }
    found.is_whole = search.questions.get() > 0;
    found
}

impl ScriptFolders {
    /// Without any of the usual folders, it is `place` itself.
    fn add(&mut self, place: &Place, folders: Option<Vec<PathBuf>>) {
        for folder in folders.unwrap_or_else(|| vec![place.path.clone()]) {
            let kind = if folder == place.path { &mut self.with_program } else { &mut self.folders };
            kind.insert(folder);
        }
    }

    /// The folders for each program in `place`. One that is `in_runtime` lies among Ren'Py's own files.
    fn add_programs(&mut self, search: &Search, place: &Place, in_runtime: bool) {
        let programs = place.programs(in_runtime);
        if programs.is_empty() {
            return;
        }
        self.has_renpy |= place.has("renpy");
        // `base` can take the place of the title's folder, in games that download their files.
        let base = search.folder(place, "base").into_iter().flatten().next().map(|base| search.place(base));
        let is_build = in_runtime || place.has("renpy") || place.has("lib");
        let places = [Some((place, is_build)), base.as_ref().map(|base| (base, base.has("update")))];
        for name in &programs {
            let after = name.char_indices().filter(|(_, c)| matches!(c, ' ' | '_')).map(|(i, _)| &name[i + 1..]);
            let names: Vec<&str> = std::iter::once(&**name).chain(after).chain(["game", "data", "launcher/game"]).collect();
            for (place, is_build) in places.into_iter().flatten() {
                let folders = search.first(place, &names);
                if folders.is_some() || is_build {
                    self.add(place, folders);
                }
            }
        }
    }
}

/// A folder that can hold a program, and what is in it.
struct Place {
    path: PathBuf,
    /// By name. Names that aren't text can look the same.
    folders: HashMap<String, Vec<PathBuf>>,
    /// By name in small letters.
    folders_in_any_case: HashMap<String, Vec<PathBuf>>,
    /// Everything else, with the links.
    others: HashSet<String>,
    /// The names of all of it, in small letters.
    all: HashSet<String>,
}

impl Place {
    fn has(&self, name: &str) -> bool {
        self.all.contains(name)
    }

    /// The names that a program here would go by. `in_runtime`, Python's own modules can lie beside
    /// it, so its script has to be there with it.
    fn programs(&self, in_runtime: bool) -> HashSet<String> {
        let others: HashSet<String> = self.others.iter().map(|name| name.to_lowercase()).collect();
        let mut names = HashSet::new();
        for file in &self.others {
            let Some((stem, kind)) = file.rsplit_once('.') else { continue };
            let stem = stem.to_lowercase();
            let is_program = match &*kind.to_ascii_lowercase() {
                "py" => !in_runtime || stem == "main" || ["", ".exe", "-32.exe"].iter().any(|end| others.contains(&format!("{stem}{end}"))),
                "exe" | "sh" => !in_runtime,
                _ => false,
            };
            if !is_program {
                continue;
            }
            let name = file.split('.').next().unwrap_or_default();
            // Some builds have two Windows programs and one script.
            names.extend(name.strip_suffix("-32").map(String::from));
            names.insert(name.to_string());
        }
        names
    }
}

struct Search<'a> {
    files: GameFiles,
    title: &'a Path,
    /// How many are left.
    questions: Cell<usize>,
}

impl Search<'_> {
    fn place(&self, path: PathBuf) -> Place {
        let mut place = Place { path, folders: HashMap::new(), folders_in_any_case: HashMap::new(), others: HashSet::new(), all: HashSet::new() };
        if let Ok(listing) = self.files.list_known(&place.path) {
            place.others.extend(listing.links.iter().filter_map(|link| Some(link.file_name()?.to_string_lossy().into_owned())));
            for item in listing.items {
                if item.is_dir() {
                    place.folders_in_any_case.entry(item.name().to_lowercase()).or_default().push(item.path());
                    place.folders.entry(item.name()).or_default().push(item.path());
                } else {
                    place.others.insert(item.name());
                }
            }
        }
        place.all = place.folders.keys().chain(&place.others).map(|name| name.to_lowercase()).collect();
        place
    }

    fn own_name(&self, path: PathBuf) -> PathBuf {
        self.files.own_name(self.title, &path).unwrap_or(path)
    }

    /// The first of these folders that exists.
    fn first(&self, place: &Place, names: &[&str]) -> Option<Vec<PathBuf>> {
        names.iter().filter(|name| **name != "renpy").find_map(|name| self.folder(place, name))
    }

    /// The folder that Ren'Py gets by this name. That can be more than one where the name isn't text.
    fn folder(&self, place: &Place, name: &str) -> Option<Vec<PathBuf>> {
        if name.is_empty() {
            return Some(vec![place.path.clone()]);
        }
        if let Some(folders) = place.folders.get(name) {
            return Some(folders.clone());
        }
        self.questions.set(self.questions.get().checked_sub(1)?);
        let path = place.path.join(name);
        if !self.files.is_dir(&path) {
            return None;
        }
        // The drive takes another name for this one.
        let mut folders = place.folders_in_any_case.get(&name.to_lowercase()).cloned().unwrap_or_default();
        folders.push(self.own_name(path));
        Some(folders)
    }
}
