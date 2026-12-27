//! What a message may say. Everything here is a fixed word, a number, or a place in VNCove's own
//! code. [`allowed`] is the gate: a message passes it before it is kept and again before it is
//! sent, because the queue is a file that something else may have changed meanwhile.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use uuid::Uuid;

/// Longest list of functions or places one crash report carries.
pub const MAX_TRACE: usize = 8;

/// A set of fixed words. The word is what is sent.
macro_rules! words {
    ($(#[$meta:meta])* $name:ident { $($variant:ident = $word:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum $name { $(#[serde(rename = $word)] $variant),+ }
        #[allow(dead_code, reason = "not every set needs both")]
        impl $name {
            pub const WORDS: &'static [&'static str] = &[$($word),+];
            pub fn word(self) -> &'static str {
                match self { $(Self::$variant => $word),+ }
            }
        }
    };
}

words! {
    /// Which switch a message belongs to.
    Kind { Crash = "crash", Usage = "usage", Deletion = "deletion" }
}

words! {
    /// Which build sent it. Dashboards count only `live`.
    Channel { Live = "live", Test = "test" }
}

words! {
    /// Parts of VNCove whose use is counted.
    Feature {
        SaveManager = "save_manager",
        ArtShelf = "art_shelf",
        MusicShelf = "music_shelf",
        Translate = "translate",
        Journal = "journal",
    }
}

words! {
    /// Why something failed. Chosen by [`super::code::code_for`]; the error's own text stays here.
    Code {
        NotFound = "not_found",
        Permission = "permission",
        ReadOnly = "read_only",
        DiskFull = "disk_full",
        GameRunning = "game_running",
        SandboxStart = "sandbox_start",
        SandboxFolder = "sandbox_folder",
        NeedsWine = "needs_wine",
        NoLauncher = "no_launcher",
        NoRuntime = "no_runtime",
        NotConfirmed = "not_confirmed",
        BadArchive = "bad_archive",
        TooLarge = "too_large",
        WrongEngine = "wrong_engine",
        UnclearPlace = "unclear_place",
        Changed = "changed",
        Link = "link",
        NoSaves = "no_saves",
        NotVerified = "not_verified",
        Unsupported = "unsupported",
        Timeout = "timeout",
        Database = "database",
        Stopped = "stopped",
        Other = "other",
    }
}

words! {
    /// What kind of crash. Rust panics first, then interface errors.
    Fault {
        UnwrapNone = "unwrap_none",
        UnwrapError = "unwrap_error",
        OutOfBounds = "out_of_bounds",
        Arithmetic = "arithmetic",
        Borrow = "borrow",
        Assertion = "assertion",
        Unreachable = "unreachable",
        Panic = "panic",
        UnexpectedClose = "unexpected_close",
        Error = "Error",
        TypeError = "TypeError",
        RangeError = "RangeError",
        ReferenceError = "ReferenceError",
        SyntaxError = "SyntaxError",
        UriError = "URIError",
        EvalError = "EvalError",
        AggregateError = "AggregateError",
        DomException = "DOMException",
    }
}

words! {
    /// How an attempt ended.
    Outcome { Ok = "ok", Failed = "failed" }
}

words! {
    /// How VNCove closed the time before.
    Before { Normal = "normal", Unexpected = "after_unexpected_close" }
}

/// Where VNCove's own code crashed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Crash {
    pub fault: Fault,
    /// `src/saves/mod.rs:120`, `assets/index-abc.js:1:2` or [`OUTSIDE`].
    pub place: String,
    pub trace: Vec<String>,
}

impl Crash {
    /// Whether VNCove can have written this. Its files may have been changed by something else.
    pub fn is_ours(&self) -> bool {
        is_place(&self.place) && self.trace.len() <= MAX_TRACE && self.trace.iter().all(|step| is_step(step))
    }
}

/// A crash in the system or a library, with no place in VNCove's own code.
pub const OUTSIDE: &str = "outside";

/// The engine is one of [`ENGINES`], never a name a game chose.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Event {
    AppOpened(Before),
    Import(&'static str, Result<(), Code>),
    Launch(&'static str, Result<(), Code>),
    Sandbox(&'static str, Result<(), Code>),
    SandboxOff(&'static str),
    Backup(&'static str, Result<(), Code>),
    Restore(&'static str, Result<(), Code>),
    GameUpdate(&'static str, Result<(), Code>),
    FeatureOpened(Feature),
    Crash(Crash),
    /// Asks for everything with this install number to be deleted.
    Deletion,
}

pub const ENGINES: &[&str] = &["renpy", "rpgmaker", "unity", "kirikiri", "tyrano", "godot", "other"];

/// Every event, whose switch it needs, and the fields it has besides [`COMMON`].
const EVENTS: &[(&str, Kind, &[&str])] = &[
    ("app_opened", Kind::Usage, &["result"]),
    ("import_finished", Kind::Usage, &["engine", "result", "code"]),
    ("game_launched", Kind::Usage, &["engine", "result", "code"]),
    ("sandbox_started", Kind::Usage, &["engine", "result", "code"]),
    ("sandbox_turned_off", Kind::Usage, &["engine"]),
    ("backup_finished", Kind::Usage, &["engine", "result", "code"]),
    ("restore_finished", Kind::Usage, &["engine", "result", "code"]),
    ("game_update_finished", Kind::Usage, &["engine", "result", "code"]),
    ("feature_opened", Kind::Usage, &["feature"]),
    ("crash", Kind::Crash, &["error", "place", "trace"]),
    ("deletion_requested", Kind::Deletion, &[]),
];

/// On every message except a deletion request, which has only the first two.
const COMMON: &[&str] = &["$geoip_disable", "channel", "app_version", "system", "system_version", "processor"];

/// What is known about this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Computer {
    pub app_version: String,
    pub system: String,
    pub system_version: String,
    pub processor: String,
}

fn name(event: &Event) -> &'static str {
    match event {
        Event::AppOpened(_) => "app_opened",
        Event::Import(..) => "import_finished",
        Event::Launch(..) => "game_launched",
        Event::Sandbox(..) => "sandbox_started",
        Event::SandboxOff(_) => "sandbox_turned_off",
        Event::Backup(..) => "backup_finished",
        Event::Restore(..) => "restore_finished",
        Event::GameUpdate(..) => "game_update_finished",
        Event::FeatureOpened(_) => "feature_opened",
        Event::Crash(_) => "crash",
        Event::Deletion => "deletion_requested",
    }
}

/// The message exactly as it is kept, shown to the reader and sent. `None` if a value isn't allowed.
pub fn build(event: &Event, install: Uuid, channel: Channel, computer: &Computer, now: i64) -> Option<Value> {
    let mut fields = Map::new();
    fields.insert("$geoip_disable".into(), true.into());
    fields.insert("channel".into(), channel.word().into());
    if *event != Event::Deletion {
        for (field, value) in [
            ("app_version", &computer.app_version),
            ("system", &computer.system),
            ("system_version", &computer.system_version),
            ("processor", &computer.processor),
        ] {
            fields.insert(field.into(), value.as_str().into());
        }
    }
    match event {
        Event::AppOpened(before) => {
            fields.insert("result".into(), before.word().into());
        }
        Event::Import(engine, end)
        | Event::Launch(engine, end)
        | Event::Sandbox(engine, end)
        | Event::Backup(engine, end)
        | Event::Restore(engine, end)
        | Event::GameUpdate(engine, end) => {
            fields.insert("engine".into(), (*engine).into());
            let outcome = if end.is_ok() { Outcome::Ok } else { Outcome::Failed };
            fields.insert("result".into(), outcome.word().into());
            if let Err(code) = end {
                fields.insert("code".into(), code.word().into());
            }
        }
        Event::SandboxOff(engine) => {
            fields.insert("engine".into(), (*engine).into());
        }
        Event::FeatureOpened(feature) => {
            fields.insert("feature".into(), feature.word().into());
        }
        Event::Crash(crash) => {
            fields.insert("error".into(), crash.fault.word().into());
            fields.insert("place".into(), crash.place.as_str().into());
            fields.insert("trace".into(), json!(crash.trace));
        }
        Event::Deletion => {}
    }
    // Random, because the usual kind of ID for this holds the exact time.
    let message = json!({
        "event": name(event),
        "uuid": Uuid::new_v4().to_string(),
        "distinct_id": install.to_string(),
        "timestamp": hour(now)?,
        // Only a deletion needs a profile: PostHog deletes by profile, and otherwise makes none.
        "options": { "process_person_profile": *event == Event::Deletion },
        "properties": fields,
    });
    allowed(&message).map(|_| message)
}

/// The time, rounded down to the hour.
fn hour(now: i64) -> Option<String> {
    let at = chrono::DateTime::from_timestamp(now - now.rem_euclid(3600), 0)?;
    Some(at.format("%Y-%m-%dT%H:%M:%S.000Z").to_string())
}

/// When a message says it happened.
pub fn time(message: &Value) -> Option<i64> {
    let text = message.get("timestamp")?.as_str()?;
    let at = chrono::DateTime::parse_from_rfc3339(text).ok()?.timestamp();
    (hour(at)? == text).then_some(at)
}

pub fn install(message: &Value) -> Option<Uuid> {
    random_id(message.get("distinct_id")?)
}

/// Whose switch the message needs, if every part of it is on the list. Otherwise `None`.
pub fn allowed(message: &Value) -> Option<Kind> {
    let message = message.as_object()?;
    let parts = ["event", "uuid", "distinct_id", "timestamp", "options", "properties"];
    if message.len() != parts.len() || !parts.iter().all(|part| message.contains_key(*part)) {
        return None;
    }
    let event = message["event"].as_str()?;
    let (_, kind, own) = EVENTS.iter().find(|(name, ..)| *name == event)?;
    random_id(&message["uuid"])?;
    random_id(&message["distinct_id"])?;
    time(&Value::Object(message.clone()))?;
    if message["options"] != json!({ "process_person_profile": *kind == Kind::Deletion }) {
        return None;
    }
    let fields = message["properties"].as_object()?;
    let common = if *kind == Kind::Deletion { &COMMON[..2] } else { COMMON };
    if !fields.keys().all(|field| common.contains(&field.as_str()) || own.contains(&field.as_str())) {
        return None;
    }
    let failed = fields.get("result").and_then(Value::as_str) == Some(Outcome::Failed.word());
    for field in common.iter().chain(*own) {
        match fields.get(*field) {
            Some(value) if value_is_allowed(event, field, value) => {}
            None if *field == "code" => {}
            _ => return None,
        }
    }
    // A code says why something failed, and nothing else has one.
    if own.contains(&"code") && fields.contains_key("code") != failed {
        return None;
    }
    if fields.contains_key("system") && !system_is_allowed(fields["system"].as_str()?, fields["system_version"].as_str()?) {
        return None;
    }
    Some(*kind)
}

fn random_id(value: &Value) -> Option<Uuid> {
    let text = value.as_str()?;
    let id = Uuid::parse_str(text).ok()?;
    (id.get_version_num() == 4 && id.to_string() == text).then_some(id)
}

fn value_is_allowed(event: &str, field: &str, value: &Value) -> bool {
    let one_of = |words: &[&str]| value.as_str().is_some_and(|v| words.contains(&v));
    match field {
        "$geoip_disable" => *value == Value::Bool(true),
        "channel" => one_of(Channel::WORDS),
        "app_version" => value.as_str().is_some_and(is_version),
        // Checked as a pair by `system_is_allowed`.
        "system" | "system_version" => value.is_string(),
        "processor" => one_of(PROCESSORS),
        "engine" => one_of(ENGINES),
        "result" if event == "app_opened" => one_of(Before::WORDS),
        "result" => one_of(Outcome::WORDS),
        "code" => one_of(Code::WORDS),
        "feature" => one_of(Feature::WORDS),
        "error" => one_of(Fault::WORDS),
        "place" => value.as_str().is_some_and(is_place),
        "trace" => value.as_array().is_some_and(|list| {
            list.len() <= MAX_TRACE && list.iter().all(|v| v.as_str().is_some_and(is_step))
        }),
        _ => false,
    }
}

pub const PROCESSORS: &[&str] = &["aarch64", "x86_64", "other"];

/// Linux distributions that are named. Any other is `other`, so that a rare one doesn't stand out.
pub const DISTRIBUTIONS: &[&str] =
    &["ubuntu", "debian", "fedora", "arch", "linuxmint", "opensuse", "manjaro", "pop", "nixos", "steamos", "other"];

fn system_is_allowed(system: &str, version: &str) -> bool {
    let number = |v: &str| (1..=4).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit());
    match system {
        "macos" | "windows" => number(version) || version == "other",
        "linux" => match version.split_once(' ') {
            Some((name, major)) => DISTRIBUTIONS.contains(&name) && number(major),
            None => DISTRIBUTIONS.contains(&version),
        },
        "other" => version == "other",
        _ => false,
    }
}

/// `1.2.3`, or that with `-alpha`, `-beta` or `-rc` and a number.
pub fn is_version(text: &str) -> bool {
    let number = |v: &str| (1..=4).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_digit());
    let (main, early) = text.split_once('-').map_or((text, None), |(main, early)| (main, Some(early)));
    let main: Vec<_> = main.split('.').collect();
    let early_ok = early.is_none_or(|early| {
        let (word, n) = early.split_once('.').map_or((early, "0"), |(word, n)| (word, n));
        ["alpha", "beta", "rc"].contains(&word) && number(n)
    });
    main.len() == 3 && main.into_iter().all(number) && early_ok
}

fn is_place(text: &str) -> bool {
    text == OUTSIDE || is_rust_place(text) || is_script_place(text)
}

/// One step of a crash's trace.
fn is_step(text: &str) -> bool {
    is_function(text) || is_script_place(text)
}

fn is_line(text: &str) -> bool {
    (1..=7).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// `src/saves/mod.rs:120`, relative to VNCove's own code.
pub fn is_rust_place(text: &str) -> bool {
    let Some((file, line)) = text.rsplit_once(':') else { return false };
    let Some(path) = file.strip_prefix("src/").and_then(|p| p.strip_suffix(".rs")) else { return false };
    is_line(line)
        && path.len() <= 80
        && path.split('/').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        })
}

/// `assets/index-Bx3_k.js:12:340`, one of the interface's own files.
pub fn is_script_place(text: &str) -> bool {
    let mut parts = text.rsplitn(3, ':');
    let (Some(column), Some(line), Some(file)) = (parts.next(), parts.next(), parts.next()) else { return false };
    let Some(name) = file.strip_prefix("assets/").and_then(|f| f.strip_suffix(".js")) else { return false };
    is_line(column)
        && is_line(line)
        && (1..=60).contains(&name.len())
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `vncove::saves::restore`, one of VNCove's own functions.
pub fn is_function(text: &str) -> bool {
    text.len() <= 120
        && text.strip_prefix("vncove::").is_some_and(|path| {
            path.split("::").all(|part| {
                !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn computer() -> Computer {
        Computer {
            app_version: "0.9.0-beta.1".into(),
            system: "macos".into(),
            system_version: "27".into(),
            processor: "aarch64".into(),
        }
    }

    fn message(event: Event) -> Value {
        build(&event, Uuid::new_v4(), Channel::Test, &computer(), 1_800_000_123).expect("allowed")
    }

    fn crash(place: &str, trace: &[&str]) -> Event {
        Event::Crash(Crash {
            fault: Fault::UnwrapNone,
            place: place.into(),
            trace: trace.iter().map(|t| t.to_string()).collect(),
        })
    }

    #[test]
    fn every_event_passes_its_own_list() {
        let failed = Err(Code::DiskFull);
        for (event, kind) in [
            (Event::AppOpened(Before::Normal), Kind::Usage),
            (Event::AppOpened(Before::Unexpected), Kind::Usage),
            (Event::Import("renpy", Ok(())), Kind::Usage),
            (Event::Launch("unity", failed), Kind::Usage),
            (Event::Sandbox("godot", Ok(())), Kind::Usage),
            (Event::SandboxOff("other"), Kind::Usage),
            (Event::Backup("renpy", failed), Kind::Usage),
            (Event::Restore("renpy", Ok(())), Kind::Usage),
            (Event::GameUpdate("tyrano", failed), Kind::Usage),
            (Event::FeatureOpened(Feature::ArtShelf), Kind::Usage),
            (crash("src/saves/mod.rs:12", &["vncove::saves::restore"]), Kind::Crash),
            (crash("assets/index-Bx_3-k.js:1:2345", &["assets/index-Bx_3-k.js:1:99"]), Kind::Crash),
            (crash(OUTSIDE, &[]), Kind::Crash),
            (Event::Deletion, Kind::Deletion),
        ] {
            assert_eq!(allowed(&message(event.clone())), Some(kind), "{event:?}");
        }
    }

    /// The whole message, so that a new field can't slip in unseen.
    #[test]
    fn a_message_has_exactly_these_fields() {
        let install = Uuid::new_v4();
        let event = Event::Launch("renpy", Err(Code::SandboxStart));
        let made = build(&event, install, Channel::Live, &computer(), 1_800_000_123).unwrap();
        assert_eq!(made, json!({
            "event": "game_launched",
            "uuid": made["uuid"],
            "distinct_id": install.to_string(),
            "timestamp": "2027-01-15T08:00:00.000Z",
            "options": { "process_person_profile": false },
            "properties": {
                "$geoip_disable": true,
                "channel": "live",
                "app_version": "0.9.0-beta.1",
                "system": "macos",
                "system_version": "27",
                "processor": "aarch64",
                "engine": "renpy",
                "result": "failed",
                "code": "sandbox_start",
            },
        }));
        let deletion = message(Event::Deletion);
        assert_eq!(deletion["properties"], json!({ "$geoip_disable": true, "channel": "test" }));
        assert_eq!(deletion["options"], json!({ "process_person_profile": true }));
    }

    #[test]
    fn anything_not_on_the_list_is_refused() {
        let good = message(Event::Launch("renpy", Err(Code::Other)));
        let with = |path: &[&str], value: Value| {
            let mut bad = good.clone();
            let (last, before) = path.split_last().unwrap();
            let mut at = &mut bad;
            for step in before {
                at = &mut at[*step];
            }
            at[*last] = value;
            bad
        };
        for (path, value) in [
            (&["title"][..], json!("Secret Garden")),
            (&["properties", "title"], json!("Secret Garden")),
            (&["properties", "place"], json!("src/lib.rs:1")),
            (&["properties", "$set"], json!({ "name": "x" })),
            (&["properties", "engine"], json!("Secret Garden")),
            (&["properties", "engine"], json!(["renpy"])),
            (&["properties", "code"], json!("Couldn’t open /Users/ana/Games")),
            (&["properties", "result"], json!("maybe")),
            (&["properties", "channel"], json!("beta")),
            (&["properties", "$geoip_disable"], json!(false)),
            (&["properties", "app_version"], json!("0.9.0-ana")),
            (&["properties", "app_version"], json!("secret garden")),
            (&["properties", "system"], json!("plan9")),
            (&["properties", "system_version"], json!("27.1 ana-macbook")),
            (&["properties", "processor"], json!("Apple M5 of Ana")),
            (&["options", "process_person_profile"], json!(true)),
            (&["options", "extra"], json!(1)),
            (&["event"], json!("$identify")),
            (&["distinct_id"], json!("ana@example.com")),
            // Not random: the first has a computer's address and the time in it, the second the time.
            (&["distinct_id"], json!("c232ab00-9414-11ec-b3c8-9f6bdeced846")),
            (&["uuid"], json!("019a0000-0000-7000-8000-000000000001")),
            (&["timestamp"], json!("2027-01-15T08:02:03.000Z")),
            (&["timestamp"], json!("yesterday")),
        ] {
            let bad = with(path, value);
            assert_eq!(allowed(&bad), None, "{bad}");
        }
        for missing in ["uuid", "options", "properties"] {
            let mut bad = good.clone();
            bad.as_object_mut().unwrap().remove(missing);
            assert_eq!(allowed(&bad), None, "without {missing}");
        }
        let mut bad = good.clone();
        bad["properties"].as_object_mut().unwrap().remove("app_version");
        assert_eq!(allowed(&bad), None);
        for junk in [json!(null), json!([]), json!("x"), json!({})] {
            assert_eq!(allowed(&junk), None);
        }
    }

    #[test]
    fn a_code_comes_only_with_a_failure() {
        let mut ok = message(Event::Backup("renpy", Ok(())));
        assert!(ok["properties"].get("code").is_none());
        ok["properties"]["code"] = json!("other");
        assert_eq!(allowed(&ok), None);
        let mut failed = message(Event::Backup("renpy", Err(Code::Other)));
        failed["properties"].as_object_mut().unwrap().remove("code");
        assert_eq!(allowed(&failed), None);
    }

    #[test]
    fn a_place_is_only_ever_in_vncoves_own_code() {
        for place in [
            "/Users/ana/.cargo/registry/src/zip-9.9/src/read.rs:10",
            "src/../../ana/diary.rs:10",
            "src/Secret Garden.rs:1",
            "src/saves/mod.rs",
            "src/saves/mod.rs:x",
            "src//mod.rs:1",
            "C:\\Users\\ana\\src\\lib.rs:1",
            "https://example.com/assets/index.js:1:1",
            "assets/../ana.js:1:1",
            "assets/Secret Garden.js:1:1",
            "assets/index.js:1",
            "",
        ] {
            assert_eq!(build(&crash(place, &[]), Uuid::new_v4(), Channel::Test, &computer(), 0), None, "{place}");
        }
        for function in ["Secret Garden", "std::fs::read", "vncove::", "vncove::a b", "vncove::saves::{closure}"] {
            let event = crash(OUTSIDE, &[function]);
            assert_eq!(build(&event, Uuid::new_v4(), Channel::Test, &computer(), 0), None, "{function}");
        }
        let long = vec!["vncove::a"; MAX_TRACE + 1];
        assert_eq!(build(&crash(OUTSIDE, &long), Uuid::new_v4(), Channel::Test, &computer(), 0), None);
    }

    #[test]
    fn systems_are_a_name_and_a_major_version() {
        for (system, version) in [("macos", "27"), ("windows", "11"), ("linux", "ubuntu 24"), ("linux", "arch"), ("other", "other")] {
            assert!(system_is_allowed(system, version), "{system} {version}");
        }
        for (system, version) in [("macos", "27.1"), ("linux", "ana-os 1"), ("linux", "ubuntu 24.04"), ("linux", "ubuntu noble"), ("windows", "")] {
            assert!(!system_is_allowed(system, version), "{system} {version}");
        }
    }
}
