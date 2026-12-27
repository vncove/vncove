//! Opt-in crash reports and usage counts. Both are off until the reader turns them on, and the
//! rules for what a message may hold are in [`message`].
//!
//! Other code calls [`count`] with a fixed [`Event`], or is wrapped in [`commands`]. Nothing here
//! can fail an action the reader started: errors in reporting are dropped.

mod code;
pub mod commands;
mod crash;
mod message;
mod sender;
mod store;
mod system;

use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use serde::Serialize;

use crash::{Before, Run};
use message::{Before as Closed, Channel, Computer, Crash, Event, Fault, OUTSIDE};
use sender::{Sender, Target};
use store::{Choices, Store};

/// Only the release workflow sets this. Any other build counts as a test or sends nothing.
const LIVE: bool = matches!(option_env!("VNCOVE_TELEMETRY"), Some(v) if same(v, "live")) && !cfg!(debug_assertions);
const TEST: bool = matches!(option_env!("VNCOVE_TELEMETRY"), Some(v) if same(v, "test")) && !cfg!(test);

const fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut at = 0;
    while at < a.len() && at < b.len() && a[at] == b[at] {
        at += 1;
    }
    at == a.len() && at == b.len()
}

/// Longest wait between two tries to send.
const LONGEST_WAIT: Duration = Duration::from_secs(30 * 60);

static TELEMETRY: OnceLock<Arc<Telemetry>> = OnceLock::new();

struct Telemetry {
    store: Store,
    run: Run,
    computer: Computer,
    /// How the last run ended, until the reader said what to do about it.
    before: Mutex<Before>,
    /// What is counted once per run, and was.
    counted: Mutex<HashSet<Event>>,
    /// How VNCove closed the time before, for this run's one `app_opened`.
    opened: Closed,
    sends: bool,
    news: (Mutex<News>, Condvar),
}

/// What the worker should look at.
struct News {
    any: bool,
    /// The reader asked for a deletion. That ends any wait between two sends.
    deletion: bool,
}

/// What a bug report can say about this computer and recent crashes.
#[derive(Debug, Serialize)]
pub struct Problem {
    computer: Computer,
    /// VNCove closed unexpectedly the last time, and the reader hasn't answered yet.
    unexpected: bool,
    /// The version that crashed, if it was another one.
    crashed_version: Option<String>,
    crashes: Vec<Crash>,
}

impl Telemetry {
    /// `notices` how the last run ended.
    fn start(folder: &Path, channel: Channel, sends: bool, notices: bool) -> io::Result<Self> {
        let computer = system::computer();
        let (run, mut before) = Run::start(folder, &computer.app_version)?;
        if !notices {
            before = Before::default();
        }
        let store = Store::new(folder.into(), channel, computer.clone());
        let opened = if before.unexpected { Closed::Unexpected } else { Closed::Normal };
        if store.choices().crash {
            let mut crashes = before.crashes.split_off(before.reported.min(before.crashes.len()));
            if before.unexpected && crashes.is_empty() && before.reported == 0 {
                crashes.push(Crash { fault: Fault::UnexpectedClose, place: OUTSIDE.into(), trace: Vec::new() });
            }
            for crash in crashes {
                let _ = store.add_from(&before.version, &Event::Crash(crash), now());
            }
            before = Before::default();
        } else if !before.unexpected {
            before = Before::default();
        }
        let this = Self {
            store,
            run,
            computer,
            before: Mutex::new(before),
            counted: Mutex::default(),
            opened,
            sends,
            // Messages may wait from the run before.
            news: (Mutex::new(News { any: true, deletion: false }), Condvar::new()),
        };
        this.count(Event::AppOpened(opened));
        Ok(this)
    }

    fn count(&self, event: Event) {
        let once = matches!(event, Event::AppOpened(_) | Event::FeatureOpened(_));
        let mut counted = lock(&self.counted);
        if once && counted.contains(&event) {
            return;
        }
        if self.store.add(&event, now()).unwrap_or(false) {
            if once {
                counted.insert(event);
            }
            self.wake();
        }
    }

    /// Note a crash of this run. It is only queued if the reader turned that on.
    fn note(&self, crash: Crash) {
        self.run.note(crash);
        self.wake();
    }

    fn queue_noted(&self) {
        // Left where they are, they can still go into a report the reader writes.
        if !self.store.choices().crash {
            return;
        }
        for crash in self.run.take_new() {
            let _ = self.store.add(&Event::Crash(crash), now());
        }
    }

    fn choose(&self, choices: Choices) -> io::Result<()> {
        if choices.crash && !self.store.choices().crash {
            // What happened before the reader agreed isn't sent.
            self.run.take_new();
        }
        self.store.choose(choices)?;
        if !choices.usage {
            lock(&self.counted).clear();
        }
        // The first count of an install that just joined.
        self.count(Event::AppOpened(self.opened));
        Ok(())
    }

    fn delete(&self) -> io::Result<()> {
        self.store.delete(now())?;
        lock(&self.counted).clear();
        lock(&self.news.0).deletion = true;
        self.wake();
        Ok(())
    }

    fn problem(&self) -> Problem {
        let before = lock(&self.before).clone();
        let mut crashes = before.crashes;
        crashes.extend(self.run.crashes());
        Problem {
            computer: self.computer.clone(),
            unexpected: before.unexpected,
            crashed_version: Some(before.version).filter(|v| !v.is_empty() && *v != self.computer.app_version),
            crashes,
        }
    }

    fn wake(&self) {
        lock(&self.news.0).any = true;
        self.news.1.notify_one();
    }

    fn wait_for_news(&self) {
        let news = self.news.1.wait_while(lock(&self.news.0), |news| !news.any);
        news.unwrap_or_else(PoisonError::into_inner).any = false;
    }

    /// `true` if a deletion ended the wait, also one that was asked for before it began.
    fn wait_or_deletion(&self, longest: Duration) -> bool {
        let news = self.news.1.wait_timeout_while(lock(&self.news.0), longest, |news| !news.deletion);
        std::mem::take(&mut news.unwrap_or_else(PoisonError::into_inner).0.deletion)
    }

    /// Queue new crashes and send what waits, for as long as VNCove runs.
    fn work(&self, target: Option<Target>) {
        let mut pause = target.as_ref().map_or(Duration::ZERO, |t| t.pause);
        let mut sender = target.map(Sender::new);
        let mut failed = 0;
        loop {
            self.wait_for_news();
            self.wait_or_deletion(std::mem::take(&mut pause));
            self.queue_noted();
            while let Some(sender) = &mut sender {
                match self.send_waiting(sender) {
                    Some(at_least) => {
                        let deletion = self.wait_or_deletion(wait_after(failed).max(at_least));
                        failed = if deletion { 0 } else { failed + 1 };
                        self.queue_noted();
                    }
                    None => {
                        failed = 0;
                        break;
                    }
                }
            }
        }
    }

    /// `Some` if anything has to be sent again.
    fn send_waiting(&self, sender: &mut Sender) -> Option<Duration> {
        let batch = self.store.to_send(now()).unwrap_or_default();
        if batch.is_empty() {
            return None;
        }
        let reply = sender.send(&batch);
        // Without a record of what arrived it would be sent for ever.
        if self.store.finish(&reply.arrived, &reply.refused).is_err() {
            return Some(LONGEST_WAIT);
        }
        let deletion_left = self.store.overview().deletion_waiting;
        reply.again.or(deletion_left.then_some(LONGEST_WAIT))
    }
}

/// Doubles from a minute up to [`LONGEST_WAIT`], plus up to a quarter, so that not everyone tries
/// again at the same moment.
fn wait_after(failed: u32) -> Duration {
    let wait = Duration::from_secs(60 << failed.min(5)).min(LONGEST_WAIT);
    wait + wait.mul_f64(f64::from(uuid::Uuid::new_v4().as_bytes()[0]) / 1024.0)
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Call once, as early as the data folder is known. If it fails, VNCove runs without reports.
pub fn start(app_data: &Path) {
    let target = Target::of_this_build();
    let channel = if LIVE { Channel::Live } else { Channel::Test };
    // Every restart of a development build would look like a crash.
    let notices = !cfg!(debug_assertions) || sender::mock().is_some();
    let started = Telemetry::start(&app_data.join("reports"), channel, target.is_some(), notices);
    let Ok(telemetry) = started else { return };
    let telemetry = Arc::new(telemetry);
    if TELEMETRY.set(telemetry.clone()).is_err() {
        return;
    }
    #[cfg(unix)]
    telemetry.run.close_on_signals();
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        usual(info);
        if let Some(telemetry) = TELEMETRY.get() {
            telemetry.note(crash::describe(info));
        }
    }));
    let worker = std::thread::Builder::new().name("reports".into());
    let _ = worker.spawn(move || telemetry.work(target));
}

/// Call when VNCove closes as it should.
pub fn close() {
    if let Some(telemetry) = TELEMETRY.get() {
        telemetry.run.close();
    }
}

fn count(event: Event) {
    if let Some(telemetry) = TELEMETRY.get() {
        telemetry.count(event);
    }
}

#[cfg(test)]
mod tests;
