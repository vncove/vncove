//! Downloads of whole games: where one is kept until it is unpacked, when VNCove gives up on it, and
//! how the reader stops it.

use std::collections::HashSet;
use std::future::Future;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::game_files::GameFiles;
use crate::title_lock::{self, TitleLock};

/// The error of a download that the reader stopped. The window doesn't show it as one.
pub const CANCELLED: &str = "DOWNLOAD_CANCELLED";

/// What the reader has stopped, by the ID that the window gave it. Each has its own, so stopping one
/// leaves the others alone.
static STOPPED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn stopped<T>(change: impl FnOnce(&mut HashSet<String>) -> T) -> T {
    let mut stopped = STOPPED.lock().unwrap_or_else(|e| e.into_inner());
    change(stopped.get_or_insert_with(HashSet::new))
}

/// Stop what has this ID. It may only be about to start.
pub fn cancel(id: String) {
    stopped(|ids| ids.insert(id));
}

/// Lets the reader stop something. Without an ID, nothing can.
pub struct Cancel(Option<String>);

impl Cancel {
    pub fn new(id: Option<String>) -> Self {
        Self(id)
    }

    pub fn is_requested(&self) -> bool {
        self.0.as_ref().is_some_and(|id| stopped(|ids| ids.contains(id)))
    }

    /// Do this unless the reader stops it, which counts at once, also while a server keeps VNCove waiting.
    pub async fn unless<T>(&self, work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
        let requested = async {
            while !self.is_requested() {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::select! {
            biased;
            () = requested => Err(CANCELLED.into()),
            done = work => if self.is_requested() { Err(CANCELLED.into()) } else { done },
        }
    }
}

impl Drop for Cancel {
    fn drop(&mut self) {
        if let Some(id) = &self.0 {
            stopped(|ids| ids.remove(id));
        }
    }
}

/// When VNCove gives up on a server. There is no limit for the whole download, since a large game
/// takes hours on a slow connection.
struct Limits {
    /// Nothing at all arrives for this long.
    silence: Duration,
    /// In each of these spans, at least `least` bytes have to arrive.
    span: Duration,
    least: u64,
    /// No game is this large.
    most: u64,
}

const LIMITS: Limits =
    Limits { silence: Duration::from_secs(45), span: Duration::from_secs(120), least: 512 << 10, most: 64 << 30 };

/// Write what a server sends to `file`. `on_progress` gets how much there is, and of how much.
pub async fn fetch(
    client: &reqwest::Client,
    url: reqwest::Url,
    file: std::fs::File,
    cancel: &Cancel,
    on_progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    cancel.unless(fetch_within(&LIMITS, client, url, file, on_progress)).await
}

async fn fetch_within(
    limits: &Limits,
    client: &reqwest::Client,
    url: reqwest::Url,
    mut file: std::fs::File,
    mut on_progress: impl FnMut(u64, Option<u64>),
) -> Result<(), String> {
    let too_large = || format!("The download is larger than {} GB, which is more than VNCove accepts.", limits.most >> 30);
    let request = tokio::time::timeout(limits.silence, client.get(url).send());
    let mut answer = request
        .await
        .map_err(|_| "The download server didn’t answer. Try again later.")?
        .map_err(|e| format!("Failed to initiate download stream: {e}"))?;
    if !answer.status().is_success() {
        return Err(format!("Download server returned HTTP {}", answer.status()));
    }
    let total = answer.content_length().filter(|total| *total > 0);
    if total.is_some_and(|total| total > limits.most) {
        return Err(too_large());
    }
    let (mut arrived, mut in_span, mut span) = (0, 0, Instant::now());
    loop {
        let more = tokio::time::timeout(limits.silence, answer.chunk())
            .await
            .map_err(|_| "The download stopped: the server sent nothing for a while. Try again later.")?
            .map_err(|e| format!("Error streaming download: {e}"))?;
        let Some(more) = more else { break };
        arrived += more.len() as u64;
        in_span += more.len() as u64;
        if arrived > limits.most {
            return Err(too_large());
        }
        file.write_all(&more).map_err(|e| format!("Couldn’t save the download: {e}"))?;
        if span.elapsed() >= limits.span {
            if in_span < limits.least && total != Some(arrived) {
                return Err("The download is too slow to finish. Try again later.".into());
            }
            (in_span, span) = (0, Instant::now());
        }
        on_progress(arrived, total);
    }
    file.flush().map_err(|e| format!("Couldn’t save the download: {e}"))
}

/// What the names in `downloads` start with. Only VNCove puts something there, and only until it is
/// unpacked.
const PREFIX: &str = ".tmp";

fn folder(app_data: &Path) -> PathBuf {
    app_data.join("downloads")
}

/// A new folder for one download, which goes with what is in it when this is dropped.
pub struct Staging {
    folder: tempfile::TempDir,
    /// Tells another running VNCove that this isn't left over. Dropped after the folder.
    _in_use: TitleLock,
}

impl Staging {
    #[allow(clippy::disallowed_methods, reason = "a new folder in VNCove’s own, where `create_dir_all` found no link")]
    pub fn new(app_data: &Path) -> Result<Self, String> {
        let failed = |e: std::io::Error| format!("Couldn’t save the download: {e}");
        let in_use = title_lock::use_downloads(app_data)?;
        GameFiles::default().and(app_data).create_dir_all(&folder(app_data)).map_err(failed)?;
        let folder = tempfile::Builder::new().prefix(PREFIX).tempdir_in(folder(app_data)).map_err(failed)?;
        Ok(Self { folder, _in_use: in_use })
    }

    pub fn path(&self) -> &Path {
        self.folder.path()
    }
}

/// Delete what downloads left behind when VNCove was closed in the middle of one. If another VNCove
/// is downloading something, this waits for the next start.
pub fn clear_leftovers(app_data: &Path) {
    let (files, folder) = (GameFiles::default().and(app_data), folder(app_data));
    // Neither this nor the names in it may be links; see `GameFiles`.
    let left = || files.items(&folder).into_iter().filter(|item| item.is_dir() && item.name().starts_with(PREFIX));
    if left().next().is_none() {
        return;
    }
    let Ok(Some(_alone)) = title_lock::have_downloads_alone(app_data) else { return };
    for item in left() {
        if let Err(e) = files.remove_dir_all(&item.path()) {
            eprintln!("Couldn’t delete an unfinished download: {e}");
        }
    }
}

#[cfg(test)]
#[allow(clippy::disallowed_methods, reason = "these are the test’s own files")]
mod tests {
    use super::*;
    use std::io::Read;
    use std::net::{TcpListener, TcpStream};

    const QUICK: Limits =
        Limits { silence: Duration::from_millis(400), span: Duration::from_millis(600), least: 1000, most: 100_000 };

    /// Answer one request on loopback with whatever `answer` writes.
    fn serve(answer: impl FnOnce(&mut TcpStream) -> std::io::Result<()> + Send + 'static) -> reqwest::Url {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 2048]);
            let _ = answer(&mut stream);
        });
        url.parse().unwrap()
    }

    fn start(stream: &mut TcpStream, length: Option<usize>) -> std::io::Result<()> {
        let length = length.map(|length| format!("Content-Length: {length}\r\n")).unwrap_or_default();
        stream.write_all(format!("HTTP/1.1 200 OK\r\nConnection: close\r\n{length}\r\n").as_bytes())
    }

    /// Send one byte at a time for as long as someone listens.
    fn drip(stream: &mut TcpStream) -> std::io::Result<()> {
        start(stream, None)?;
        loop {
            stream.write_all(b"x")?;
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    async fn run(url: reqwest::Url, limits: &Limits, cancel: &Cancel) -> (Result<(), String>, Vec<u8>) {
        let kept = tempfile::NamedTempFile::new().unwrap();
        let client = reqwest::Client::new();
        let done = cancel.unless(fetch_within(limits, &client, url, kept.reopen().unwrap(), |_, _| {})).await;
        (done, std::fs::read(kept.path()).unwrap())
    }

    #[tokio::test]
    async fn a_download_arrives_whole() {
        let url = serve(|stream| start(stream, Some(5)).and_then(|()| stream.write_all(b"whole")));
        assert_eq!(run(url, &QUICK, &Cancel::new(None)).await, (Ok(()), b"whole".to_vec()));
    }

    #[tokio::test]
    async fn a_server_that_goes_silent_is_given_up_on() {
        let url = serve(|stream| {
            start(stream, Some(1000))?;
            stream.write_all(b"part")?;
            std::thread::sleep(Duration::from_secs(20));
            Ok(())
        });
        let begun = Instant::now();
        let error = run(url, &QUICK, &Cancel::new(None)).await.0.unwrap_err();
        assert!(error.contains("sent nothing for a while"), "{error}");
        assert!(begun.elapsed() < Duration::from_secs(10));

        let never_answers = serve(|_| { std::thread::sleep(Duration::from_secs(20)); Ok(()) });
        let error = run(never_answers, &QUICK, &Cancel::new(None)).await.0.unwrap_err();
        assert!(error.contains("didn’t answer"), "{error}");
    }

    /// Something keeps arriving, so it never counts as silent.
    #[tokio::test]
    async fn a_server_that_drips_for_ever_is_given_up_on() {
        let cancel = Cancel::new(None);
        let done = tokio::time::timeout(Duration::from_secs(10), run(serve(drip), &QUICK, &cancel)).await;
        let error = done.expect("it has to end").0.unwrap_err();
        assert!(error.contains("too slow"), "{error}");
    }

    #[tokio::test]
    async fn a_server_that_sends_too_much_is_cut_off() {
        let endless = serve(|stream| {
            start(stream, None)?;
            loop {
                stream.write_all(&[0; 10_000])?;
            }
        });
        let (done, kept) = run(endless, &QUICK, &Cancel::new(None)).await;
        assert!(done.unwrap_err().contains("larger than"));
        assert!(kept.len() as u64 <= QUICK.most);

        let says_so = serve(|stream| start(stream, Some(100_001)));
        let (done, kept) = run(says_so, &QUICK, &Cancel::new(None)).await;
        assert!(done.unwrap_err().contains("larger than"));
        assert!(kept.is_empty());
    }

    /// Two at once: the reader stops one, which waits for a silent server, and the other goes on.
    #[tokio::test]
    async fn stopping_one_download_leaves_the_other_alone() {
        let patient = Limits { silence: Duration::from_secs(20), ..QUICK };
        let silent = serve(|stream| {
            start(stream, Some(1000))?;
            std::thread::sleep(Duration::from_secs(20));
            Ok(())
        });
        let other = serve(|stream| {
            start(stream, Some(5))?;
            std::thread::sleep(Duration::from_millis(900));
            stream.write_all(b"other")
        });
        let (one, two) = (Cancel::new(Some("one".into())), Cancel::new(Some("two".into())));
        let begun = Instant::now();
        let stop = async {
            tokio::time::sleep(Duration::from_millis(300)).await;
            cancel("one".into());
        };
        let ((first, _), second, ()) = tokio::join!(run(silent, &patient, &one), run(other, &patient, &two), stop);
        assert_eq!(first, Err(CANCELLED.into()));
        assert_eq!(second, (Ok(()), b"other".to_vec()));
        assert!(begun.elapsed() < Duration::from_secs(10), "it waited for the server");
    }

    #[tokio::test]
    async fn stopping_counts_just_before_the_start_and_just_after_the_end() {
        cancel("early".into());
        let early = Cancel::new(Some("early".into()));
        let done = early.unless(async { panic!("it must not start") as Result<(), String> }).await;
        assert_eq!(done, Err(CANCELLED.into()));

        let late = Cancel::new(Some("late".into()));
        let done = late.unless(async { cancel("late".into()); Ok(()) }).await;
        assert_eq!(done, Err(CANCELLED.into()));

        // It says nothing about the next one.
        drop(late);
        assert!(!Cancel::new(Some("late".into())).is_requested());
    }

    fn put(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "x").unwrap();
    }

    #[test]
    fn a_start_clears_only_what_downloads_left() {
        let temp = tempfile::tempdir().unwrap();
        let (left, other) = (temp.path().join("downloads/.tmpAbC123/game.zip"), temp.path().join("downloads/kept/file"));
        put(&left);
        put(&other);
        clear_leftovers(temp.path());
        assert!(!left.parent().unwrap().exists());
        assert!(other.exists());
        assert!(temp.path().join("downloads").exists());
    }

    /// Locks are between open files, so this is also how two running VNCoves see each other.
    #[test]
    fn a_start_leaves_a_download_of_another_vncove_alone() {
        let temp = tempfile::tempdir().unwrap();
        let (one, two) = (Staging::new(temp.path()).unwrap(), Staging::new(temp.path()).unwrap());
        put(&one.path().join("game.zip"));
        clear_leftovers(temp.path());
        assert!(one.path().join("game.zip").exists());
        drop(two);
        clear_leftovers(temp.path());
        assert!(one.path().join("game.zip").exists());
        let folder = one.path().to_path_buf();
        drop(one);
        assert!(!folder.exists());
        put(&folder.join("game.zip"));
        clear_leftovers(temp.path());
        assert!(!folder.exists());
    }

    #[test]
    #[cfg(unix)]
    fn a_start_follows_no_link_out_of_the_folder() {
        let (temp, outside) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let precious = outside.path().join(".tmpMine/file");
        put(&precious);
        // The whole folder is a link, then something in it, then something in a leftover.
        std::os::unix::fs::symlink(outside.path(), temp.path().join("downloads")).unwrap();
        clear_leftovers(temp.path());
        assert!(precious.exists());
        assert!(Staging::new(temp.path()).is_err());
        std::fs::remove_file(temp.path().join("downloads")).unwrap();

        let left = temp.path().join("downloads/.tmpLeft");
        put(&left.join("game.zip"));
        std::os::unix::fs::symlink(outside.path(), left.join("inside")).unwrap();
        std::os::unix::fs::symlink(outside.path().join(".tmpMine"), temp.path().join("downloads/.tmpLink")).unwrap();
        clear_leftovers(temp.path());
        assert!(!left.exists());
        assert!(precious.exists());
    }
}
