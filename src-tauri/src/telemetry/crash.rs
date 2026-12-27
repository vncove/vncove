//! Notices crashes. VNCove marks that it runs and clears the mark when it closes. A mark that is
//! still there at the next start, on the same computer session, means it closed unexpectedly.
//!
//! The mark and the notes about crashes are made with every switch off too, because the reader is
//! asked after a crash whether they want to report it. They hold a place in VNCove's code and never
//! the error's text, stay on this computer, and are deleted once they were used or declined.

use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use super::message::{is_function, is_rust_place, is_version, Crash, Fault, MAX_TRACE, OUTSIDE};
use super::store::{create_folder, read_small, remove};
use super::system;

/// Different crashes that one run notes.
const MAX_NOTES: usize = 20;

/// What the running copy of VNCove writes about itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Mark {
    session: String,
    version: String,
    /// How many notes were queued as reports already.
    reported: usize,
}

/// How the run before this one ended.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Before {
    pub unexpected: bool,
    pub version: String,
    pub crashes: Vec<Crash>,
    /// How many of `crashes` were queued as reports already.
    pub reported: usize,
}

/// This run. Dropping it doesn't clear the mark, only [`Run::close`] does.
pub struct Run {
    notes: PathBuf,
    /// Locked while VNCove runs. `None` for a second copy, which must not read the first one's
    /// mark as a crash.
    mark: Option<Mutex<(File, Mark)>>,
    seen: Mutex<HashSet<Crash>>,
}

impl Run {
    pub fn start(folder: &Path, version: &str) -> io::Result<(Self, Before)> {
        create_folder(folder)?;
        let notes = folder.join("crashes.jsonl");
        #[allow(clippy::disallowed_methods, reason = "VNCove's own data folder")]
        let mut file =
            File::options().create(true).truncate(false).read(true).write(true).open(folder.join("running.json"))?;
        // The last run may still be on its way out.
        let mut tries = 0;
        while file.try_lock().is_err() && tries < 10 {
            tries += 1;
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if tries == 10 {
            return Ok((Self { notes, mark: None, seen: Mutex::default() }, Before::default()));
        }
        let mut text = String::new();
        // A damaged mark still says that VNCove didn't close.
        let _ = Read::by_ref(&mut file).take(4096).read_to_string(&mut text);
        let left: Mark = serde_json::from_str(&text).unwrap_or_default();
        let session = system::session();
        let before = Before {
            unexpected: !text.is_empty() && (left == Mark::default() || system::same_session(&left.session, &session)),
            version: Some(left.version).filter(|version| is_version(version)).unwrap_or_default(),
            crashes: read_notes(&notes),
            reported: left.reported,
        };
        remove(&notes)?;
        let mark = Mark { session, version: version.into(), reported: 0 };
        write_mark(&mut file, &mark)?;
        Ok((Self { notes, mark: Some(Mutex::new((file, mark))), seen: Mutex::default() }, before))
    }

    /// Note a crash. Each one only once, however often it happens.
    pub fn note(&self, crash: Crash) {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        if self.mark.is_none() || seen.len() >= MAX_NOTES || !seen.insert(crash.clone()) {
            return;
        }
        let Ok(mut line) = serde_json::to_vec(&crash) else { return };
        line.push(b'\n');
        #[allow(clippy::disallowed_methods, reason = "VNCove's own data folder")]
        let file = File::options().create(true).append(true).open(&self.notes);
        // There is nowhere to report that a report failed.
        let _ = file.and_then(|mut file| file.write_all(&line));
    }

    /// Crashes noted in this run.
    pub fn crashes(&self) -> Vec<Crash> {
        if self.mark.is_some() { read_notes(&self.notes) } else { Vec::new() }
    }

    /// Crashes noted since the last call. Marked as taken, so the next start doesn't repeat them.
    pub fn take_new(&self) -> Vec<Crash> {
        let Some(mark) = &self.mark else { return Vec::new() };
        let mut mark = mark.lock().unwrap_or_else(PoisonError::into_inner);
        let (file, mark) = &mut *mark;
        let mut crashes = read_notes(&self.notes);
        let new = crashes.split_off(mark.reported.min(crashes.len()));
        if !new.is_empty() {
            mark.reported += new.len();
            let _ = write_mark(file, mark);
        }
        new
    }

    /// VNCove closes as it should. Must stay safe to call twice.
    pub fn close(&self) {
        if let Some(mark) = &self.mark {
            let _ = mark.lock().unwrap_or_else(PoisonError::into_inner).0.set_len(0);
            let _ = remove(&self.notes);
        }
    }

    /// Being told to end, by a sign-out or `kill`, isn't a crash either.
    #[cfg(unix)]
    pub fn close_on_signals(&self) {
        use std::os::fd::AsRawFd;
        use std::sync::atomic::{AtomicI32, Ordering};
        static MARK: AtomicI32 = AtomicI32::new(-1);
        extern "C" fn ended(signal: libc::c_int) {
            // SAFETY: only calls that are allowed in a signal handler. The file stays open for as
            // long as VNCove runs.
            unsafe {
                libc::ftruncate(MARK.load(Ordering::Relaxed), 0);
                libc::signal(signal, libc::SIG_DFL);
                libc::raise(signal);
            }
        }
        let Some(mark) = &self.mark else { return };
        MARK.store(mark.lock().unwrap_or_else(PoisonError::into_inner).0.as_raw_fd(), Ordering::Relaxed);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            // SAFETY: the handler has the right signature and lives as long as the program.
            unsafe { libc::signal(signal, ended as *const () as libc::sighandler_t) };
        }
    }
}

fn write_mark(file: &mut File, mark: &Mark) -> io::Result<()> {
    file.rewind()?;
    file.set_len(0)?;
    file.write_all(&serde_json::to_vec(mark)?)
}

/// Only what VNCove can have written, because something else may have changed the file.
fn read_notes(path: &Path) -> Vec<Crash> {
    let text = read_small(path).unwrap_or_default();
    text.lines().filter_map(|line| serde_json::from_str(line).ok()).filter(Crash::is_ours).take(MAX_NOTES).collect()
}

/// A released Windows build has no function names, and looking for them takes Windows a while.
const TRACES: bool = cfg!(debug_assertions) || !cfg!(windows);

/// What may be said about a panic.
pub fn describe(info: &std::panic::PanicHookInfo<'_>) -> Crash {
    let text = info.payload_as_str().unwrap_or_default();
    let place = info.location().map(|at| format!("{}:{}", at.file().replace('\\', "/"), at.line()));
    Crash {
        fault: fault(text),
        place: place.filter(|place| is_rust_place(place)).unwrap_or_else(|| OUTSIDE.into()),
        trace: if TRACES { own_functions(&std::backtrace::Backtrace::force_capture().to_string()) } else { Vec::new() },
    }
}

/// The kind of panic, from how the standard library words it. The text itself is dropped.
fn fault(text: &str) -> Fault {
    let starts = |words: &[&str]| words.iter().any(|word| text.starts_with(word));
    if starts(&["called `Option::unwrap()`"]) {
        Fault::UnwrapNone
    } else if starts(&["called `Result::unwrap"]) {
        Fault::UnwrapError
    } else if text.contains("out of bounds") || text.contains("out of range") || text.contains("char boundary") {
        Fault::OutOfBounds
    } else if starts(&["attempt to "]) {
        Fault::Arithmetic
    } else if starts(&["already borrowed", "already mutably borrowed", "RefCell already"]) {
        Fault::Borrow
    } else if starts(&["assertion "]) {
        Fault::Assertion
    } else if starts(&["internal error: entered unreachable code", "not implemented", "not yet implemented"]) {
        Fault::Unreachable
    } else {
        Fault::Panic
    }
}

/// VNCove's own functions in a backtrace, innermost first.
fn own_functions(backtrace: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for line in backtrace.lines() {
        let Some((_, path)) = line.split_once("tauri_app_lib::") else { continue };
        let end = path.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == ':')).unwrap_or(path.len());
        // `::h` and 16 digits is the compiler's own mark.
        let parts = path[..end].split("::").filter(|part| {
            let hash = part.strip_prefix('h').is_some_and(|h| h.len() == 16 && h.bytes().all(|b| b.is_ascii_hexdigit()));
            !part.is_empty() && !hash
        });
        let name = format!("vncove::{}", parts.collect::<Vec<_>>().join("::"));
        if name.starts_with("vncove::telemetry::") || found.last() == Some(&name) || !is_function(&name) {
            continue;
        }
        found.push(name);
        if found.len() == MAX_TRACE {
            break;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn crash(line: u32) -> Crash {
        Crash { fault: Fault::Panic, place: format!("src/lib.rs:{line}"), trace: vec![] }
    }

    fn start(folder: &Path) -> (Run, Before) {
        Run::start(folder, "0.9.0").unwrap()
    }

    #[test]
    fn a_run_that_closed_is_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        let (run, before) = start(dir.path());
        assert_eq!(before, Before::default());
        run.note(crash(1));
        run.close();
        run.close();
        drop(run);
        assert!(!start(dir.path()).1.unexpected);
        assert!(!dir.path().join("crashes.jsonl").exists());
    }

    #[test]
    fn a_run_that_never_closed_is_noticed_once_with_its_crashes() {
        let dir = tempfile::tempdir().unwrap();
        let (run, _) = start(dir.path());
        run.note(crash(1));
        run.note(crash(1));
        run.note(crash(2));
        assert_eq!(run.take_new(), [crash(1), crash(2)]);
        assert!(run.take_new().is_empty());
        run.note(crash(3));
        drop(run);
        let (run, before) = start(dir.path());
        assert!(before.unexpected);
        assert_eq!(before.version, "0.9.0");
        assert_eq!(before.crashes, [crash(1), crash(2), crash(3)]);
        assert_eq!(before.reported, 2);
        run.close();
        drop(run);
        assert_eq!(start(dir.path()).1, Before { unexpected: false, ..Before::default() });
    }

    #[test]
    fn notes_that_something_else_wrote_are_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let (run, _) = start(dir.path());
        run.note(crash(1));
        let ours = vec!["vncove::saves::restore".to_string(), "assets/index-a.js:1:2".into()];
        let good = Crash { trace: ours.clone(), ..crash(2) };
        for changed in [
            Crash { place: "/Users/ana/Secret Garden".into(), ..crash(3) },
            Crash { trace: vec!["Secret Garden".into()], ..crash(3) },
            Crash { trace: vec![ours[0].clone(); MAX_TRACE + 1], ..crash(3) },
            good.clone(),
        ] {
            run.note(changed);
        }
        assert_eq!(run.crashes(), [crash(1), good.clone()]);
        // Windows lets nobody read the mark while VNCove runs.
        drop(run);
        let path = dir.path().join("running.json");
        let text = fs::read_to_string(&path).unwrap().replace("0.9.0", "Secret Garden");
        assert!(text.contains("Secret Garden"));
        fs::write(&path, text).unwrap();
        let before = start(dir.path()).1;
        assert!(before.unexpected);
        assert_eq!((before.version.as_str(), before.crashes), ("", vec![crash(1), good]));
    }

    #[test]
    fn a_restarted_computer_is_not_a_crash() {
        let dir = tempfile::tempdir().unwrap();
        drop(start(dir.path()));
        let path = dir.path().join("running.json");
        let mut mark: Mark = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        mark.session = "1".into();
        fs::write(&path, serde_json::to_vec(&mark).unwrap()).unwrap();
        assert!(!start(dir.path()).1.unexpected);
        // Half a mark can't say which session it was from.
        fs::write(&path, "{\"sess").unwrap();
        assert!(start(dir.path()).1.unexpected);
    }

    #[test]
    fn a_second_copy_leaves_the_first_ones_mark_alone() {
        let dir = tempfile::tempdir().unwrap();
        let (first, _) = start(dir.path());
        first.note(crash(1));
        let (second, before) = start(dir.path());
        assert!(!before.unexpected);
        second.note(crash(2));
        second.close();
        drop(second);
        assert_eq!(first.crashes(), [crash(1)]);
        drop(first);
        assert!(start(dir.path()).1.unexpected);
    }

    #[test]
    fn notes_stop_at_a_limit() {
        let dir = tempfile::tempdir().unwrap();
        let (run, _) = start(dir.path());
        (0..100).for_each(|line| run.note(crash(line)));
        assert_eq!(run.crashes().len(), MAX_NOTES);
    }

    #[test]
    fn the_kind_of_a_panic_comes_from_its_first_words() {
        for (text, kind) in [
            ("called `Option::unwrap()` on a `None` value", Fault::UnwrapNone),
            ("called `Result::unwrap()` on an `Err` value: \"/Users/ana/Secret Garden\"", Fault::UnwrapError),
            ("index out of bounds: the len is 3 but the index is 9", Fault::OutOfBounds),
            ("attempt to subtract with overflow", Fault::Arithmetic),
            ("Secret Garden is broken", Fault::Panic),
        ] {
            assert_eq!(fault(text), kind);
        }
    }

    #[test]
    fn a_backtrace_keeps_only_our_function_names() {
        let trace = "\
   0: std::panicking::begin_panic_handler\n             at /rustc/abc/library/std/src/panicking.rs:1:1
   1: tauri_app_lib::telemetry::crash::describe::h0123456789abcdef
   2: tauri_app_lib::saves::restore::h0123456789abcdef\n             at /Users/ana/VNCove/src-tauri/src/saves/mod.rs:3:4
   3: tauri_app_lib::saves::restore::{{closure}}::h0123456789abcdef
   4: <tauri_app_lib::db::Game as core::clone::Clone>::clone
   5: core::ops::function::FnOnce::call_once<tauri_app_lib::run::{closure#0}, ()>
   6: tauri_app_lib::{{closure}}::h0123456789abcdef
   7: main\n";
        let names = own_functions(trace);
        assert_eq!(names, ["vncove::saves::restore", "vncove::db::Game", "vncove::run"]);
        assert!(names.iter().all(|name| is_function(name)));
        assert_eq!(own_functions(&"  1: tauri_app_lib::a\n  2: tauri_app_lib::b\n".repeat(20)).len(), MAX_TRACE);
    }

    /// A real panic, whose text holds private things.
    #[test]
    fn a_real_panic_is_described_without_its_text() {
        let caught = std::sync::Arc::new(Mutex::new(None));
        let keep = caught.clone();
        let ours = std::thread::current().id();
        let old = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().id() == ours {
                *keep.lock().unwrap() = Some(describe(info));
            } else {
                old(info);
            }
        }));
        let missing = std::path::Path::new("/Users/ana/Secret Garden");
        let _ = std::panic::catch_unwind(|| File::open(missing).map_err(|e| (e, missing)).unwrap());
        let crash = caught.lock().unwrap().take().unwrap();
        // This one happens inside the standard library, whose path isn't ours to tell.
        let _ = std::panic::catch_unwind(|| "ana".repeat(usize::MAX));
        let _ = std::panic::take_hook();
        assert_eq!(caught.lock().unwrap().take().unwrap().place, OUTSIDE);
        assert_eq!(crash.fault, Fault::UnwrapError);
        assert!(crash.place.starts_with("src/telemetry/crash.rs:"), "{}", crash.place);
        assert!(!serde_json::to_string(&crash).unwrap().contains("ana"));
    }
}
