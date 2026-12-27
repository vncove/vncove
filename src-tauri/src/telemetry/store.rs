//! What VNCove keeps on this computer about reports: the reader's two choices, the random install
//! number, and the messages that wait or were sent. It is one file, so turning reports off removes
//! the choice, the number and the queue in one step. With both off there is no file.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

use super::message::{self, Channel, Computer, Event, Kind};

/// Most messages that wait to be sent. The oldest make room.
pub const MAX_WAITING: usize = 50;
/// How long a message waits before it is deleted unsent.
pub const MAX_AGE: i64 = 7 * 24 * 3600;
/// How many sent messages the reader can look back at.
pub const MAX_SENT: usize = 50;
/// The file is far smaller than this. Anything larger isn't VNCove's.
const MAX_FILE: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choices {
    pub crash: bool,
    pub usage: bool,
}

impl Choices {
    pub fn any(self) -> bool {
        self.crash || self.usage
    }

    fn allow(self, kind: Kind) -> bool {
        match kind {
            Kind::Crash => self.crash,
            Kind::Usage => self.usage,
            Kind::Deletion => true,
        }
    }
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    choices: Choices,
    /// Made when the reader turns the first switch on, removed with the last.
    install: Option<Uuid>,
    /// Whether a message with this install number may have left the computer.
    contacted: bool,
    waiting: Vec<Value>,
    sent: Vec<Value>,
    /// Deletion requests that still have to be sent. They outlive the switches.
    deletions: Vec<Value>,
}

/// What the reader sees in Settings.
#[derive(Debug, Default, Serialize)]
pub struct Overview {
    pub choices: Choices,
    pub waiting: Vec<Value>,
    pub sent: Vec<Value>,
    /// Something may have been sent, so there is something to delete.
    pub contacted: bool,
    /// VNCove hasn't been able to send a deletion request yet.
    pub deletion_waiting: bool,
}

pub struct Store {
    folder: PathBuf,
    channel: Channel,
    computer: Computer,
    lock: Mutex<()>,
}

impl Store {
    pub fn new(folder: PathBuf, channel: Channel, computer: Computer) -> Self {
        Self { folder, channel, computer, lock: Mutex::new(()) }
    }

    pub fn overview(&self) -> Overview {
        let saved = self.read();
        Overview {
            choices: saved.choices,
            waiting: saved.waiting,
            sent: saved.sent,
            contacted: saved.contacted,
            deletion_waiting: !saved.deletions.is_empty(),
        }
    }

    pub fn choices(&self) -> Choices {
        self.read().choices
    }

    /// Save the reader's choice. A switch that goes off takes its waiting messages with it, and
    /// the last one takes everything.
    pub fn choose(&self, choices: Choices) -> io::Result<()> {
        self.change(|saved| {
            saved.choices = choices;
            if choices.any() {
                saved.install.get_or_insert_with(Uuid::new_v4);
                saved.waiting.retain(|m| message::allowed(m).is_some_and(|kind| choices.allow(kind)));
            } else {
                forget(saved);
            }
        })
    }

    /// Turn both off, forget everything here, and ask for what was sent to be deleted.
    pub fn delete(&self, now: i64) -> io::Result<()> {
        self.change(|saved| {
            if let (Some(install), true) = (saved.install, saved.contacted) {
                saved.deletions.extend(message::build(&Event::Deletion, install, self.channel, &self.computer, now));
            }
            saved.choices = Choices::default();
            forget(saved);
        })
    }

    /// Queue a message about `event`, if the reader turned that kind on.
    pub fn add(&self, event: &Event, now: i64) -> io::Result<bool> {
        self.add_from(&self.computer.app_version, event, now)
    }

    /// The same for something that happened in another version of VNCove.
    pub fn add_from(&self, version: &str, event: &Event, now: i64) -> io::Result<bool> {
        // Without a choice there is nothing to change, and nothing may be written.
        if !self.choices().any() {
            return Ok(false);
        }
        let computer = Computer { app_version: version.into(), ..self.computer.clone() };
        let mut added = false;
        self.change(|saved| {
            let Some(install) = saved.install else { return };
            let Some(made) = message::build(event, install, self.channel, &computer, now) else { return };
            if !message::allowed(&made).is_some_and(|kind| saved.choices.allow(kind)) {
                return;
            }
            saved.waiting.push(made);
            tidy(saved, self.channel, now);
            added = true;
        })?;
        Ok(added)
    }

    /// The messages to send now. Checked again here, because the file may have been changed.
    pub fn to_send(&self, now: i64) -> io::Result<Vec<Value>> {
        let before = self.read();
        if before.waiting.is_empty() && before.deletions.is_empty() {
            return Ok(Vec::new());
        }
        let mut batch = Vec::new();
        self.change(|saved| {
            tidy(saved, self.channel, now);
            saved.contacted |= !saved.waiting.is_empty();
            // Reports first: a deletion only covers what arrived before it.
            batch = saved.waiting.iter().chain(&saved.deletions).cloned().collect();
        })?;
        Ok(batch)
    }

    /// These messages are done: they arrived, or PostHog will never take them. A deletion request
    /// isn't given up, because the reader was promised it.
    pub fn finish(&self, arrived: &[String], refused: &[String]) -> io::Result<()> {
        self.change(|saved| {
            let id = |m: &Value| m["uuid"].as_str().unwrap_or_default().to_string();
            saved.deletions.retain(|m| !arrived.contains(&id(m)));
            for message in std::mem::take(&mut saved.waiting) {
                if arrived.contains(&id(&message)) {
                    saved.sent.push(message);
                } else if !refused.contains(&id(&message)) {
                    saved.waiting.push(message);
                }
            }
            let extra = saved.sent.len().saturating_sub(MAX_SENT);
            saved.sent.drain(..extra);
        })
    }

    fn path(&self) -> PathBuf {
        self.folder.join("reports.json")
    }

    /// A missing or damaged file means that both switches are off.
    fn read(&self) -> Saved {
        read_small(&self.path()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// Read, change and write as one step, also when VNCove runs twice.
    fn change(&self, edit: impl FnOnce(&mut Saved)) -> io::Result<()> {
        let _here = self.guard();
        create_folder(&self.folder)?;
        let _everywhere = lock_file(&self.folder.join("reports.lock"))?;
        // One that can't be opened right now isn't an empty one.
        match crate::game_files::chosen::open(&self.path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut saved = self.read();
        edit(&mut saved);
        if saved == Saved::default() {
            remove(&self.path().with_extension("new"))?;
            return remove(&self.path());
        }
        replace(&self.path(), &serde_json::to_vec_pretty(&saved)?)
    }

    fn guard(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn forget(saved: &mut Saved) {
    saved.install = None;
    saved.contacted = false;
    saved.waiting.clear();
    saved.sent.clear();
}

/// Drop messages that are too old, too many, or not what VNCove would write.
fn tidy(saved: &mut Saved, channel: Channel, now: i64) {
    let ours = |m: &Value| m["properties"]["channel"] == channel.word();
    let (choices, install) = (saved.choices, saved.install);
    saved.waiting.retain(|m| {
        let kind = message::allowed(m).filter(|kind| *kind != Kind::Deletion && choices.allow(*kind));
        // A clock that was set back must not keep a message for longer.
        let fresh = message::time(m).is_some_and(|at| (now - MAX_AGE..=now + 3600).contains(&at));
        kind.is_some() && fresh && ours(m) && message::install(m) == install
    });
    let extra = saved.waiting.len().saturating_sub(MAX_WAITING);
    saved.waiting.drain(..extra);
    saved.deletions.retain(|m| message::allowed(m) == Some(Kind::Deletion) && ours(m));
    let extra = saved.deletions.len().saturating_sub(MAX_WAITING);
    saved.deletions.drain(..extra);
}

pub fn read_small(path: &Path) -> Option<String> {
    use std::io::Read;
    let mut text = String::new();
    let read = crate::game_files::chosen::open(path).ok()?.take(MAX_FILE + 1).read_to_string(&mut text).ok()?;
    (read as u64 <= MAX_FILE).then_some(text)
}

/// Only the reader's own account may look inside.
pub fn create_folder(folder: &Path) -> io::Result<()> {
    crate::game_files::chosen::create_dir_all(folder)?;
    #[cfg(unix)]
    #[allow(clippy::disallowed_methods, reason = "VNCove's own data folder")]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

#[allow(clippy::disallowed_methods, reason = "VNCove's own data folder")]
pub fn remove(path: &Path) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Replace the file as a whole, so that a crash never leaves half of one. Only one may do this at a
/// time. Windows refuses the usual way while someone reads the file; `rename` knows another.
#[allow(clippy::disallowed_methods, reason = "VNCove's own data folder")]
fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    let mut options = File::options();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    io::Write::write_all(&mut options.open(&new)?, bytes)?;
    std::fs::rename(&new, path)
}

/// Held until the file is dropped.
#[allow(clippy::disallowed_methods, reason = "VNCove's own data folder")]
fn lock_file(path: &Path) -> io::Result<File> {
    let file = File::options().create(true).truncate(false).write(true).open(path)?;
    file.lock()?;
    Ok(file)
}

#[cfg(test)]
pub mod tests {
    use super::super::message::{Before, Code, Crash, Fault, Feature};
    use super::*;
    use serde_json::json;
    use std::fs;

    pub const NOW: i64 = 1_800_000_123;
    pub const BOTH: Choices = Choices { crash: true, usage: true };

    pub fn store(folder: &Path) -> Store {
        let computer = Computer {
            app_version: "0.9.0".into(),
            system: "macos".into(),
            system_version: "27".into(),
            processor: "aarch64".into(),
        };
        Store::new(folder.join("reports"), Channel::Test, computer)
    }

    pub fn crash() -> Event {
        Event::Crash(Crash { fault: Fault::Panic, place: "src/lib.rs:1".into(), trace: vec![] })
    }

    const OPENED: Event = Event::AppOpened(Before::Normal);

    fn ids(messages: &[Value]) -> Vec<String> {
        messages.iter().map(|m| m["uuid"].as_str().unwrap().to_string()).collect()
    }

    #[test]
    fn nothing_is_written_until_the_reader_turns_something_on() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        assert!(!store.add(&OPENED, NOW).unwrap());
        assert!(!store.add(&crash(), NOW).unwrap());
        assert!(store.to_send(NOW).unwrap().is_empty());
        assert_eq!(store.overview().choices, Choices::default());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        // Saying no isn't kept either.
        store.choose(Choices::default()).unwrap();
        assert!(!store.path().exists());
    }

    #[test]
    fn each_switch_lets_only_its_own_kind_through() {
        for (choices, events) in [
            (Choices { crash: true, usage: false }, vec!["crash"]),
            (Choices { crash: false, usage: true }, vec!["app_opened"]),
            (BOTH, vec!["crash", "app_opened"]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let store = store(dir.path());
            store.choose(choices).unwrap();
            store.add(&crash(), NOW).unwrap();
            store.add(&OPENED, NOW).unwrap();
            let batch = store.to_send(NOW).unwrap();
            assert_eq!(batch.iter().map(|m| &m["event"]).collect::<Vec<_>>(), events);
        }
    }

    #[test]
    fn the_install_number_lasts_until_both_switches_are_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        let first = store.read().install.unwrap();
        store.choose(Choices { crash: false, usage: true }).unwrap();
        assert_eq!(store.read().install, Some(first));
        store.choose(Choices::default()).unwrap();
        assert!(!store.path().exists());
        store.choose(BOTH).unwrap();
        assert_ne!(store.read().install, Some(first));
    }

    #[test]
    fn turning_a_switch_off_empties_its_queue() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        store.add(&crash(), NOW).unwrap();
        store.add(&OPENED, NOW).unwrap();
        store.choose(Choices { crash: true, usage: false }).unwrap();
        assert_eq!(store.read().waiting.len(), 1);
        assert_eq!(store.read().waiting[0]["event"], "crash");
        store.choose(Choices::default()).unwrap();
        store.choose(BOTH).unwrap();
        assert!(store.to_send(NOW).unwrap().is_empty());
    }

    #[test]
    fn the_queue_keeps_the_newest_fifty_for_seven_days() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        for i in 0..60 {
            store.add(&OPENED, NOW + i * 3600).unwrap();
        }
        let last = NOW + 59 * 3600;
        let batch = store.to_send(last).unwrap();
        assert_eq!(batch.len(), MAX_WAITING);
        assert_eq!(message::time(&batch[0]), Some((NOW + 10 * 3600) / 3600 * 3600));
        assert_eq!(store.to_send(last + MAX_AGE).unwrap().len(), 0);
        assert!(store.read().waiting.is_empty());

        // Written while the clock was a year ahead.
        store.add(&OPENED, NOW + 365 * 24 * 3600).unwrap();
        assert!(store.to_send(NOW).unwrap().is_empty());
    }

    #[test]
    fn sent_messages_stay_readable_exactly_as_they_were() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        store.add(&OPENED, NOW).unwrap();
        store.add(&crash(), NOW).unwrap();
        store.add(&Event::FeatureOpened(Feature::Journal), NOW).unwrap();
        let batch = store.to_send(NOW).unwrap();
        let ids = ids(&batch);
        store.finish(&ids[..1], &ids[1..2]).unwrap();
        let seen = store.overview();
        assert_eq!(seen.sent, batch[..1]);
        assert_eq!(seen.waiting, batch[2..]);

        for _ in 0..MAX_SENT + 5 {
            store.add(&OPENED, NOW).unwrap();
            let id = self::ids(&store.to_send(NOW).unwrap());
            store.finish(&id, &[]).unwrap();
        }
        assert_eq!(store.overview().sent.len(), MAX_SENT);
    }

    #[test]
    fn deleting_forgets_everything_here_and_asks_for_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        let install = store.read().install.unwrap();
        store.add(&OPENED, NOW).unwrap();
        let sent = ids(&store.to_send(NOW).unwrap());
        store.finish(&sent, &[]).unwrap();
        store.add(&crash(), NOW).unwrap();
        store.delete(NOW).unwrap();

        let seen = store.overview();
        assert_eq!(seen.choices, Choices::default());
        assert!(seen.waiting.is_empty() && seen.sent.is_empty() && seen.deletion_waiting);
        // It waits for a connection for as long as it takes, whatever the switches say.
        let later = NOW + 100 * MAX_AGE;
        store.choose(BOTH).unwrap();
        store.choose(Choices::default()).unwrap();
        let batch = store.to_send(later).unwrap();
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0]["event"], "deletion_requested");
        assert_eq!(batch[0]["distinct_id"], install.to_string());
        store.finish(&[], &ids(&batch)).unwrap();
        assert_eq!(store.to_send(later).unwrap(), batch);
        store.finish(&ids(&batch), &[]).unwrap();
        assert!(!store.path().exists());
    }

    #[test]
    fn there_is_nothing_to_delete_before_anything_was_sent() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        store.add(&OPENED, NOW).unwrap();
        store.delete(NOW).unwrap();
        assert!(!store.path().exists());
    }

    #[test]
    fn a_reply_that_comes_after_switching_off_brings_nothing_back() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        store.add(&OPENED, NOW).unwrap();
        let ids = ids(&store.to_send(NOW).unwrap());
        store.choose(Choices::default()).unwrap();
        store.finish(&ids, &[]).unwrap();
        assert!(!store.path().exists());
    }

    #[test]
    fn a_changed_file_can_not_send_anything_else() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        store.add(&OPENED, NOW).unwrap();
        let mut file: Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        let good = file["waiting"][0].clone();
        let with = |edit: &dyn Fn(&mut Value)| {
            let mut m = good.clone();
            edit(&mut m);
            m
        };
        let waiting = json!([
            with(&|m| m["properties"]["title"] = json!("Secret Garden")),
            with(&|m| m["distinct_id"] = json!(Uuid::new_v4().to_string())),
            with(&|m| m["properties"]["channel"] = json!("live")),
            "Secret Garden",
            good,
        ]);
        file["waiting"] = waiting.clone();
        file["deletions"] = waiting;
        fs::write(store.path(), file.to_string()).unwrap();
        assert_eq!(store.to_send(NOW).unwrap(), [good]);
    }

    #[test]
    fn a_damaged_file_counts_as_off() {
        let dir = tempfile::tempdir().unwrap();
        let store = store(dir.path());
        store.choose(BOTH).unwrap();
        for junk in ["", "{", "[]", "null", &" ".repeat(MAX_FILE as usize + 1)] {
            fs::write(store.path(), junk).unwrap();
            assert_eq!(store.choices(), Choices::default());
            assert!(!store.add(&OPENED, NOW).unwrap());
            assert!(store.to_send(NOW).unwrap().is_empty());
        }
    }

    /// Two windows of VNCove, each with its own store.
    #[test]
    fn two_running_copies_do_not_lose_each_others_messages() {
        let dir = tempfile::tempdir().unwrap();
        store(dir.path()).choose(BOTH).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    let store = store(dir.path());
                    for _ in 0..10 {
                        store.add(&Event::Backup("renpy", Err(Code::Other)), NOW).unwrap();
                    }
                });
            }
        });
        assert_eq!(store(dir.path()).overview().waiting.len(), 40);
    }
}
