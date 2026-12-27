//! The parts together, against a stand-in for PostHog on this computer.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde_json::Value;

use super::message::{allowed, Code, Feature};
use super::sender::tests::Mock;
use super::*;
use crate::db::Game;

const BOTH: Choices = Choices { crash: true, usage: true };
const OFF: Choices = Choices { crash: false, usage: false };

pub fn game(engine: &str) -> Game {
    serde_json::from_value(serde_json::json!({
        "id": "title", "title": "Title", "path": "/nowhere", "engine": engine, "sandboxed": true,
        "status": "reading", "dev_status": "released", "date_added": "", "play_time_secs": 0, "tags": [],
    }))
    .unwrap()
}

fn crash(line: u32) -> Crash {
    Crash { fault: Fault::Panic, place: format!("src/lib.rs:{line}"), trace: vec!["vncove::run".into()] }
}

/// VNCove with its data in `dir`, sending to `mock`.
struct App {
    telemetry: Arc<Telemetry>,
    sender: Sender,
}

impl App {
    fn start(dir: &Path, mock: &Mock) -> Self {
        let telemetry = Arc::new(Telemetry::start(&dir.join("reports"), Channel::Test, true, true).unwrap());
        Self { telemetry, sender: Sender::new(mock.target()) }
    }

    fn send(&mut self) -> Option<Duration> {
        self.telemetry.queue_noted();
        self.telemetry.send_waiting(&mut self.sender)
    }

    fn close(self) {
        self.telemetry.run.close();
    }
}

fn events(messages: &[Value]) -> Vec<String> {
    messages.iter().map(|m| m["event"].as_str().unwrap().to_string()).collect()
}

#[test]
fn with_both_switches_off_nothing_is_sent_also_after_a_crash() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    for _ in 0..3 {
        let mut app = App::start(dir.path(), &mock);
        app.telemetry.count(Event::Launch("renpy", Ok(())));
        app.telemetry.count(Event::FeatureOpened(Feature::Journal));
        app.telemetry.note(crash(1));
        assert_eq!(app.send(), None);
        assert!(!dir.path().join("reports/reports.json").exists());
        // Dropped without closing, so the next start finds a crash.
    }
    assert!(mock.requests.lock().unwrap().is_empty());
    let problem = App::start(dir.path(), &mock).telemetry.problem();
    assert!(problem.unexpected);
    assert_eq!(problem.crashes, [crash(1)]);
}

#[test]
fn turning_reports_on_says_nothing_about_the_time_before() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let mut app = App::start(dir.path(), &mock);
    app.telemetry.count(Event::Backup("renpy", Ok(())));
    app.telemetry.note(crash(1));
    app.telemetry.choose(BOTH).unwrap();
    app.telemetry.note(crash(2));
    app.send();
    assert_eq!(events(&mock.seen()), ["app_opened", "crash"]);
    assert_eq!(mock.seen()[1]["properties"]["place"], "src/lib.rs:2");
}

#[test]
fn a_crash_is_sent_once_whenever_it_is_found() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let mut app = App::start(dir.path(), &mock);
    app.telemetry.choose(Choices { crash: true, usage: false }).unwrap();
    app.telemetry.note(crash(1));
    app.telemetry.note(crash(1));
    app.send();
    // This one came too late to be sent.
    app.telemetry.note(crash(2));
    drop(app);

    let mut app = App::start(dir.path(), &mock);
    assert!(!app.telemetry.problem().unexpected, "asked although it is reported already");
    app.send();
    let places: Vec<_> = mock.seen().iter().map(|m| m["properties"]["place"].clone()).collect();
    assert_eq!(places, ["src/lib.rs:1", "src/lib.rs:2"]);
    drop(app);

    // Killed, or crashed in a library: no note was made.
    let mut app = App::start(dir.path(), &mock);
    app.send();
    assert_eq!(mock.seen()[2]["properties"]["error"], "unexpected_close");
    app.close();
    let mut app = App::start(dir.path(), &mock);
    app.send();
    assert_eq!(mock.seen().len(), 3);

    // The report about the crash itself is enough.
    app.telemetry.note(crash(3));
    app.send();
    drop(app);
    App::start(dir.path(), &mock).send();
    assert_eq!(mock.seen().len(), 4);
}

#[test]
fn a_session_tells_how_the_one_before_it_ended() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let app = App::start(dir.path(), &mock);
    app.telemetry.choose(Choices { crash: false, usage: true }).unwrap();
    app.close();
    App::start(dir.path(), &mock).close();
    drop(App::start(dir.path(), &mock));
    let mut app = App::start(dir.path(), &mock);
    app.send();
    let ends: Vec<_> = mock.seen().iter().map(|m| m["properties"]["result"].clone()).collect();
    assert_eq!(ends, ["normal", "normal", "normal", "after_unexpected_close"]);
}

#[test]
fn a_feature_is_counted_once_per_run() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let mut app = App::start(dir.path(), &mock);
    app.telemetry.choose(BOTH).unwrap();
    for _ in 0..3 {
        app.telemetry.count(Event::FeatureOpened(Feature::ArtShelf));
        app.telemetry.count(Event::Backup("renpy", Err(Code::DiskFull)));
        app.telemetry.choose(BOTH).unwrap();
    }
    app.send();
    let seen = events(&mock.seen());
    assert_eq!(seen.iter().filter(|e| *e == "feature_opened").count(), 1);
    assert_eq!(seen.iter().filter(|e| *e == "app_opened").count(), 1);
    assert_eq!(seen.iter().filter(|e| *e == "backup_finished").count(), 3);
}

#[test]
fn messages_wait_while_offline_and_are_gone_when_switched_off() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let mut app = App::start(dir.path(), &mock);
    app.telemetry.choose(BOTH).unwrap();
    *mock.answers.lock().unwrap() = vec![(503, ""), (200, "retry")];
    assert!(app.send().is_some() && app.send().is_some());
    assert_eq!(app.telemetry.store.overview().waiting.len(), 1);
    app.telemetry.choose(OFF).unwrap();
    assert_eq!(app.send(), None);
    assert_eq!(mock.requests.lock().unwrap().len(), 2);
    // Turned on again, this run counts for the new install number.
    app.telemetry.choose(BOTH).unwrap();
    assert_eq!(events(&app.telemetry.store.overview().waiting), ["app_opened"]);
}

#[test]
fn deleting_sends_one_request_with_the_old_number() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let mut app = App::start(dir.path(), &mock);
    app.telemetry.choose(BOTH).unwrap();
    app.send();
    let install = mock.seen()[0]["distinct_id"].clone();
    app.telemetry.count(Event::Backup("renpy", Ok(())));
    app.telemetry.delete().unwrap();
    app.send();
    app.send();
    let seen = mock.seen();
    assert_eq!(events(&seen), ["app_opened", "deletion_requested"]);
    assert_eq!(seen[1]["distinct_id"], install);
    assert!(!dir.path().join("reports/reports.json").exists());

    // Someone who joins again is someone new.
    app.telemetry.choose(BOTH).unwrap();
    app.send();
    assert_eq!(events(&mock.seen())[2], "app_opened");
    assert_ne!(mock.seen()[2]["distinct_id"], install);
}

#[test]
fn the_worker_sends_without_being_asked_and_nothing_waits_for_it() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let app = App::start(dir.path(), &mock);
    let (telemetry, target) = (app.telemetry.clone(), mock.target());
    std::thread::spawn(move || telemetry.work(Some(target)));
    app.telemetry.choose(BOTH).unwrap();
    app.telemetry.note(crash(1));
    let since = Instant::now();
    while mock.seen().len() < 2 && since.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(events(&mock.seen()), ["app_opened", "crash"]);

    // A server that never answers.
    let slow = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let target = Target::at(&format!("http://{}", slow.local_addr().unwrap()), "phc_mock", Duration::ZERO);
    let dir = tempfile::tempdir().unwrap();
    let app = App::start(dir.path(), &mock);
    let telemetry = app.telemetry.clone();
    std::thread::spawn(move || telemetry.work(Some(target)));
    app.telemetry.choose(BOTH).unwrap();
    slow.accept().unwrap();
    let since = Instant::now();
    app.telemetry.count(Event::Backup("renpy", Ok(())));
    app.close();
    assert!(since.elapsed() < Duration::from_secs(2), "{:?}", since.elapsed());
}

#[test]
fn what_waits_from_the_run_before_is_sent_at_the_next_start() {
    for closed in [true, false] {
        let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
        let app = App::start(dir.path(), &mock);
        app.telemetry.choose(Choices { crash: true, usage: false }).unwrap();
        if closed {
            app.telemetry.note(crash(1));
            app.telemetry.queue_noted();
            app.close();
        } else {
            drop(app);
        }
        // Nothing happens in this run that would wake the worker.
        let app = App::start(dir.path(), &mock);
        let (telemetry, target) = (app.telemetry.clone(), mock.target());
        std::thread::spawn(move || telemetry.work(Some(target)));
        let start = Instant::now();
        while mock.seen().is_empty() && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(events(&mock.seen()), ["crash"], "closed: {closed}");
    }
}

/// Waits until `event` has arrived.
fn arrives(mock: &Mock, event: &str) -> bool {
    let since = Instant::now();
    while since.elapsed() < Duration::from_secs(20) {
        if events(&mock.seen()).iter().any(|seen| seen == event) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[test]
fn a_deletion_doesnt_wait_and_only_the_first_message_does() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    // An install that sent something before, so there is something to delete.
    let mut app = App::start(dir.path(), &mock);
    app.telemetry.choose(BOTH).unwrap();
    app.send();
    app.close();
    let app = App::start(dir.path(), &mock);
    let telemetry = app.telemetry.clone();
    let target = Target::at(&mock.host, "phc_mock", Duration::from_secs(3600));
    std::thread::spawn(move || telemetry.work(Some(target)));
    // Until the worker waits.
    std::thread::sleep(Duration::from_millis(200));
    app.telemetry.delete().unwrap();
    assert!(arrives(&mock, "deletion_requested"));
    app.telemetry.choose(BOTH).unwrap();
    app.telemetry.count(Event::Backup("renpy", Ok(())));
    assert!(arrives(&mock, "backup_finished"), "waited again");
}

#[test]
fn a_deletion_goes_out_while_failed_messages_wait() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    *mock.answers.lock().unwrap() = vec![(503, "")];
    let app = App::start(dir.path(), &mock);
    let (telemetry, target) = (app.telemetry.clone(), mock.target());
    app.telemetry.choose(BOTH).unwrap();
    std::thread::spawn(move || telemetry.work(Some(target)));
    assert!(arrives(&mock, "app_opened"));
    std::thread::sleep(Duration::from_millis(200));
    // Other news doesn't cut the wait short.
    app.telemetry.count(Event::Backup("renpy", Ok(())));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(mock.requests.lock().unwrap().len(), 1);
    app.telemetry.delete().unwrap();
    assert!(arrives(&mock, "deletion_requested"));
}

#[test]
fn a_deletion_made_during_another_send_goes_out_right_after_it() {
    use std::io::Read;
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let target = Target::at(&format!("http://{}", server.local_addr().unwrap()), "phc_mock", Duration::ZERO);
    let dir = tempfile::tempdir().unwrap();
    let app = App::start(dir.path(), &Mock::start());
    app.telemetry.choose(BOTH).unwrap();
    let telemetry = app.telemetry.clone();
    std::thread::spawn(move || telemetry.work(Some(target)));
    let (first, _) = server.accept().unwrap();
    app.telemetry.delete().unwrap();
    drop(first);
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut next, _) = server.accept().unwrap();
        next.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
        let mut text = Vec::new();
        let _ = next.read_to_end(&mut text);
        tell.send(String::from_utf8_lossy(&text).into_owned())
    });
    let text = told.recv_timeout(Duration::from_secs(20)).expect("no second try");
    assert!(text.contains("deletion_requested"), "{text}");
}

#[test]
fn waits_grow_up_to_half_an_hour() {
    for (failed, minutes) in [(0, 1), (1, 2), (4, 16), (5, 30), (60, 30)] {
        let wait = wait_after(failed).as_secs();
        assert!((minutes * 60..=minutes * 75).contains(&wait), "{failed}: {wait}");
    }
}

/// None of these may leave the computer, in any spelling.
const PRIVATE: &[&str] = &[
    "Secret Garden", "SecretGarden", "ana-lopez", "Ana's MacBook", "Dirty Diary", "Velvet Studio", "v9098765",
    "chapter-of-shame", "my private note", "1-1-LT1.save",
];

/// A reader with a private library, in which everything goes wrong.
fn everything_goes_wrong(home: &Path) -> Vec<Event> {
    let library = home.join("Dirty Diary");
    let title = library.join("Secret Garden");
    let ad = home.join("data");
    let put = |file: PathBuf, bytes: &[u8]| {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, bytes).unwrap();
    };
    put(title.join("game/saves/1-1-LT1.save"), b"my private note");
    put(title.join("chapter-of-shame.txt"), b"my private note");
    put(library.join("SecretGarden.zip"), b"my private note");
    fs::create_dir_all(&ad).unwrap();
    let game = |engine: &str, path: &Path, sandboxed: bool| Game {
        title: "Secret Garden".into(),
        path: path.to_string_lossy().into(),
        developer: Some("Velvet Studio".into()),
        vndb_id: Some("v9098765".into()),
        notes: Some("my private note".into()),
        sandboxed,
        ..self::game(engine)
    };
    let end = |error: String| {
        assert!(!error.is_empty());
        Err(code::code_for(&error))
    };
    let mut found = Vec::new();
    for zip in ["SecretGarden.zip", "missing-SecretGarden.zip"] {
        found.push(Event::Import("renpy", end(crate::scanner::import_zip(&library.join(zip), &ad, |_| {}).err().unwrap().to_string())));
    }
    found.push(Event::Import("other", end(crate::installs::copy_folder(&library.join("chapter-of-shame"), &ad).err().unwrap())));
    for sandboxed in [true, false] {
        for engine in ["renpy", "unity", "rpgmaker", "kirikiri", "tyrano", "godot", "other", "Secret Garden Engine"] {
            for path in [&title, &library.join("gone/Secret Garden"), &title.join("chapter-of-shame.txt")] {
                let game = game(engine, path, sandboxed);
                let known = crate::engine_from_str(engine).as_str();
                let opened = crate::launch_plan::LaunchPlan::new(&game, &ad, Some("1-1-LT1.save".into())).map(|_| ());
                // An engine without a program to start fails at the next step.
                let opened: Result<(), String> = opened.and_then(|()| Err(format!("Couldn’t start {}: No such file", path.display())));
                found.push(Event::Launch(known, end(opened.unwrap_err())));
                let save = title.join("game/saves/1-1-LT1.save");
                if let Err(e) = crate::saves::restore_backup(&save, &game, &ad) {
                    found.push(Event::Restore(known, end(e)));
                }
                if let Err(e) = crate::saves::history::run(&game, &ad, "restore", 98765, None) {
                    found.push(Event::Restore(known, end(e)));
                }
            }
        }
    }
    found
}

#[test]
fn nothing_private_is_ever_queued_or_sent() {
    let (dir, mock) = (tempfile::tempdir().unwrap(), Mock::start());
    let home = dir.path().join("ana-lopez");
    let mut app = App::start(&home, &mock);
    app.telemetry.choose(BOTH).unwrap();
    let seen_places = std::cell::RefCell::new(0);
    let check = |app: &mut App| {
        let mut texts: Vec<String> = walkdir::WalkDir::new(home.join("reports"))
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| fs::read_to_string(e.path()).unwrap_or_default())
            .collect();
        app.send();
        texts.extend(mock.requests.lock().unwrap().iter().map(|(head, body)| format!("{head}{body}")));
        texts.push(serde_json::to_string(&app.telemetry.problem()).unwrap());
        for text in &texts {
            for word in PRIVATE.iter().copied().chain([home.to_str().unwrap()]) {
                assert!(!text.to_lowercase().contains(&word.to_lowercase()), "{word} is in {text}");
            }
        }
        *seen_places.borrow_mut() += texts.len();
    };

    let found = everything_goes_wrong(&home);
    assert!(found.len() > 100, "{}", found.len());
    let kinds: HashSet<_> = found.iter().map(|e| format!("{e:?}")).collect();
    assert!(kinds.len() >= 15, "{kinds:?}");
    for event in found {
        app.telemetry.count(event);
        if app.telemetry.store.overview().waiting.len() >= 40 {
            check(&mut app);
        }
    }

    // Panics with private text, at the place where they happen.
    let telemetry = app.telemetry.clone();
    let here = std::thread::current().id();
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == here { telemetry.note(crash::describe(info)) } else { usual(info) }
    }));
    for private in PRIVATE {
        for boom in [
            &(|| if !private.is_empty() { panic!("{private}") }) as &dyn Fn(),
            &|| if !private.is_empty() { std::panic::panic_any(private.to_string()) },
            &|| drop(fs::read(home.join(private)).map_err(|_| home.join(private)).unwrap()),
            &|| { let _ = PRIVATE.iter().find(|word| word.is_empty()).expect(private); },
            &|| assert_eq!(private.to_string(), "x"),
            &|| assert!(private[private.len() + 1..].is_empty()),
        ] {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(boom));
        }
    }
    let _ = std::panic::take_hook();
    assert!(app.telemetry.problem().crashes.len() >= 5);
    check(&mut app);

    // Notes and places that something else wrote. A VNDB number alone could be a file name.
    for private in PRIVATE.iter().filter(|word| **word != "v9098765") {
        let place = format!("src/{private}.rs:1");
        app.telemetry.count(Event::Crash(Crash { fault: Fault::Panic, place, trace: vec![] }));
        let trace = vec![format!("vncove::{private}!")];
        app.telemetry.count(Event::Crash(Crash { fault: Fault::Panic, place: OUTSIDE.into(), trace }));
        assert!(app.telemetry.store.add_from(private, &Event::AppOpened(Closed::Normal), now()).is_ok_and(|added| !added));
    }
    check(&mut app);

    let seen = mock.seen();
    assert!(seen.len() > 100 && *seen_places.borrow() > 10);
    assert!(seen.iter().all(|m| allowed(m).is_some()));
}
