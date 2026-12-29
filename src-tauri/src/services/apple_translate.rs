//! On-device Apple Translation bridge (macOS).
//!
//! Compiles a small Swift helper that uses the system Translation framework,
//! then translates all dialogue lines in a **single** helper process (one window).
#![allow(clippy::disallowed_methods, reason = "works in VNCove’s own data folder, which no contained game can write to")]

// Several imports/helpers are only reachable on macOS; keep non-macOS builds
// warning-free under `clippy -D warnings`.
#![cfg_attr(
    not(target_os = "macos"),
    allow(unused_imports, dead_code, clippy::needless_return)
)]

use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::tool::tool;
use std::sync::{mpsc, LazyLock, Mutex};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

static JOBS: LazyLock<Mutex<HashMap<String, mpsc::Sender<()>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub struct TranslationJob {
    id: String,
    cancel: mpsc::Receiver<()>,
}

impl TranslationJob {
    pub fn register(id: String) -> Result<Self, String> {
        let (sender, cancel) = mpsc::channel();
        let mut jobs = JOBS.lock().map_err(|e| e.to_string())?;
        if jobs.contains_key(&id) {
            return Err("Translation already running.".into());
        }
        jobs.insert(id.clone(), sender);
        Ok(Self { id, cancel })
    }

    // Read stdout concurrently. A long translation can fill the pipe before
    // the helper exits, so polling its status alone would deadlock.
    fn wait(&self, mut child: std::process::Child) -> Result<std::process::Output, String> {
        let mut stdout = child.stdout.take().ok_or("Missing translation output")?;
        let output = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            stdout.read_to_end(&mut bytes).map(|_| bytes)
        });
        loop {
            if self.cancel.recv_timeout(Duration::from_millis(50)).is_ok() {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Translation cancelled.".into());
            }
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                let stdout = output.join().map_err(|_| "Could not read translation output")?
                    .map_err(|e| e.to_string())?;
                return Ok(std::process::Output { status, stdout, stderr: Vec::new() });
            }
        }
    }
}

impl Drop for TranslationJob {
    fn drop(&mut self) {
        if let Ok(mut jobs) = JOBS.lock() {
            jobs.remove(&self.id);
        }
    }
}

pub fn cancel(job_id: &str) {
    if let Some(sender) = JOBS.lock().ok().and_then(|jobs| jobs.get(job_id).cloned()) {
        let _ = sender.send(());
    }
}

static COMPILE_LOCK: Mutex<()> = Mutex::new(());

/// Swift source embedded at compile time so packaged builds don't need the source tree.
const SWIFT_SOURCE: &str = include_str!("../../native/apple_translate/main.swift");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppleTranslateRequest {
    pub source: String,
    pub target: String,
    pub texts: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AppleTranslateResponse {
    translations: Vec<String>,
    source: String,
    target: String,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TranslateProgressEvent {
    pub job_id: String,
    pub phase: String,
    pub done: u32,
    pub total: u32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_target: Option<String>,
}

fn helpers_dir(app_data: &Path) -> PathBuf {
    app_data.join("helpers")
}

fn helper_bin(app_data: &Path) -> PathBuf {
    helpers_dir(app_data).join("vncove-apple-translate")
}

/// Simple FNV-1a 64-bit hash of a string — no extra crate needed.
fn compute_hash(s: &str) -> String {
    let mut hash: u64 = 14695981039346656037;
    for byte in s.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{hash:016x}")
}

const XCODE: &str = "/Applications/Xcode.app";

/// The folder of Apple's developer tools that is selected, if there is one. Unlike starting
/// `swiftc`, asking for it never opens Apple's installer window.
fn selected_tools() -> Option<PathBuf> {
    let found = tool("/usr/bin/xcode-select").arg("-p").output().ok().filter(|out| out.status.success())?;
    Some(PathBuf::from(String::from_utf8(found.stdout).ok()?.trim()))
}

/// How to start the Swift compiler, or nothing if it isn't installed: `swiftc` is then only a
/// stand-in that asks to install the tools. Prefers the full Xcode toolchain (SwiftUI macros,
/// Translation) over the Command Line Tools.
fn swiftc_invocation(xcode: &Path, selected: Option<&Path>) -> Option<(String, Vec<String>)> {
    let developer = xcode.join("Contents/Developer");
    let xcode_swiftc = developer.join("Toolchains/XcodeDefault.xctoolchain/usr/bin/swiftc");
    let xcode_sdk = developer.join("Platforms/MacOSX.platform/Developer/SDKs/MacOSX.sdk");
    if xcode_swiftc.exists() && xcode_sdk.exists() {
        return Some((
            xcode_swiftc.to_string_lossy().into_owned(),
            vec!["-sdk".into(), xcode_sdk.to_string_lossy().into_owned()],
        ));
    }
    // The selected folder may have been deleted since.
    let selected = selected?;
    ["usr/bin/swiftc", "Toolchains/XcodeDefault.xctoolchain/usr/bin/swiftc"]
        .iter()
        .any(|swiftc| selected.join(swiftc).exists())
        .then(|| ("swiftc".into(), vec![]))
}

fn swiftc() -> Option<(String, Vec<String>)> {
    swiftc_invocation(Path::new(XCODE), selected_tools().as_deref())
}

/// Whether the helper was built from the source of this version.
fn helper_is_current(app_data: &Path) -> bool {
    let built_from = fs::read_to_string(helpers_dir(app_data).join("apple_translate.hash")).unwrap_or_default();
    helper_bin(app_data).exists() && built_from.trim() == compute_hash(SWIFT_SOURCE)
}

/// Ensure the Apple Translate helper binary exists (compile once with swiftc).
/// Uses embedded Swift source (`SWIFT_SOURCE`) instead of looking up the source tree,
/// so packaged builds work without the repo present.
pub fn ensure_helper(app_data: &Path) -> Result<PathBuf, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_data;
        return Err("Apple Translate is only available on macOS.".into());
    }
    #[cfg(target_os = "macos")]
    {
        let bin = helper_bin(app_data);
        let helpers = helpers_dir(app_data);
        fs::create_dir_all(&helpers).map_err(|e| e.to_string())?;

        if helper_is_current(app_data) {
            return Ok(bin);
        }

        let _guard = COMPILE_LOCK.lock().map_err(|e| e.to_string())?;
        // Re-check after acquiring lock
        if helper_is_current(app_data) {
            return Ok(bin);
        }

        let compiler = swiftc().ok_or("Apple Translate needs Apple’s Command Line Tools. To install them, run xcode-select --install in Terminal.")?;

        // Write embedded source to a temp file
        let src_path = helpers.join("apple_translate_src.swift");
        fs::write(&src_path, SWIFT_SOURCE)
            .map_err(|e| format!("Could not write Swift source: {e}"))?;

        let _ = fs::remove_file(&bin);
        let (swiftc, mut base_args) = compiler.clone();
        let arch_target = match std::env::consts::ARCH {
            "aarch64" => "arm64-apple-macosx15.0",
            "x86_64" => "x86_64-apple-macosx15.0",
            other => other,
        };
        base_args.extend([
            "-O".into(),
            "-target".into(),
            arch_target.into(),
            "-o".into(),
            bin.to_string_lossy().into_owned(),
            src_path.to_string_lossy().into_owned(),
        ]);
        let status = tool(&swiftc)
            .args(&base_args)
            .status()
            .map_err(|e| format!("Could not run swiftc (install Xcode): {e}"))?;
        if !status.success() {
            // Retry without -target flag for bare CLT environments
            let (swiftc2, mut args2) = compiler;
            args2.extend([
                "-O".into(),
                "-o".into(),
                bin.to_string_lossy().into_owned(),
                src_path.to_string_lossy().into_owned(),
            ]);
            let status2 = tool(&swiftc2)
                .args(&args2)
                .status()
                .map_err(|e| format!("swiftc failed: {e}"))?;
            if !status2.success() {
                return Err(
                    "Couldn’t set up Apple Translate. It needs macOS 15 or later and Apple’s Command Line Tools. To install them, run xcode-select --install in Terminal."
                        .into(),
                );
            }
        }

        // Save the hash so we only rebuild when source changes
        let _ = fs::write(helpers.join("apple_translate.hash"), compute_hash(SWIFT_SOURCE));
        Ok(bin)
    }
}

fn emit_progress(app: &AppHandle, ev: TranslateProgressEvent) {
    let _ = app.emit("translate-progress", &ev);
}

/// Translate many strings with Apple Translation in **one** helper session.
/// Emits `translate-progress` events. Never re-spawns mid-job (avoids window spam).
pub fn translate_batch(
    app: &AppHandle,
    app_data: &Path,
    source: &str,
    target: &str,
    texts: &[String],
    job: TranslationJob,
) -> Result<Vec<String>, String> {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, app_data, source, target, texts, job);
        return Err("Translation is currently only supported on macOS".into());
    }

    #[cfg(target_os = "macos")]
    {
        if texts.is_empty() {
            return Ok(vec![]);
        }

        let job_id = job.id.clone();
        let total = texts.len() as u32;
        emit_progress(
            app,
            TranslateProgressEvent {
                job_id: job_id.clone(),
                phase: "preparing".into(),
                done: 0,
                total,
                message: "Preparing Apple Translate…".into(),
                sample_source: None,
                sample_target: None,
            },
        );

    let bin = ensure_helper(app_data)?;
    if job.cancel.try_recv().is_ok() {
        return Err("Translation cancelled.".into());
    }

    emit_progress(
        app,
        TranslateProgressEvent {
            job_id: job_id.clone(),
            phase: "translating".into(),
            done: 0,
            total,
            message: format!("Apple Translate · 0 of {total} lines…"),
            sample_source: texts.first().cloned(),
            sample_target: None,
        },
    );

    // One job file + one process: avoids opening a helper window per chunk.
    let job_dir = helpers_dir(app_data).join("jobs");
    fs::create_dir_all(&job_dir).map_err(|e| e.to_string())?;
    // Clean up dialogue on success, cancellation, and helper launch errors.
    let job_path = tempfile::NamedTempFile::new_in(job_dir)
        .map_err(|e| e.to_string())?.into_temp_path();
    let req = AppleTranslateRequest {
        source: source.to_string(),
        target: target.to_string(),
        texts: texts.to_vec(),
    };
    {
        let json = serde_json::to_vec(&req).map_err(|e| e.to_string())?;
        fs::write(&job_path, json).map_err(|e| format!("Could not write translate job: {e}"))?;
    }

    let mut child = tool(&bin)
        .args(["--file", &job_path.to_string_lossy()])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start Apple Translate helper: {e}"))?;

    // Drain stderr; throttle events so the WebView main thread is not flooded.
    if let Some(stderr) = child.stderr.take() {
        let app2 = app.clone();
        let job_id = job_id.clone();
        std::thread::spawn(move || {
            let reader = BufReader::new(stderr);
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            let mut last_done = 0u32;
            for line in reader.lines().map_while(Result::ok) {
                if let Some(rest) = line.strip_prefix("PROGRESS ") {
                    let mut parts = rest.split_whitespace();
                    if let (Some(d), Some(t)) = (parts.next(), parts.next()) {
                        if let (Ok(d), Ok(t)) = (d.parse::<u32>(), t.parse::<u32>()) {
                            let t = t.max(1);
                            let d = d.min(t);
                            let step = (t / 40).clamp(1, 25);
                            let elapsed = last_emit.elapsed() >= Duration::from_millis(200);
                            let milestone = d == 1 || d == t || d.saturating_sub(last_done) >= step;
                            if !(elapsed || milestone) {
                                continue;
                            }
                            last_emit = Instant::now();
                            last_done = d;
                            emit_progress(
                                &app2,
                                TranslateProgressEvent {
                                    job_id: job_id.clone(),
                                    phase: "translating".into(),
                                    done: d,
                                    total: t,
                                    message: format!("Apple Translate · {d} of {t} lines…"),
                                    sample_source: None,
                                    sample_target: None,
                                },
                            );
                        }
                    }
                } else if let Some(msg) = line.strip_prefix("STATUS ") {
                    emit_progress(
                        &app2,
                        TranslateProgressEvent {
                            job_id: job_id.clone(),
                            phase: "translating".into(),
                            done: 0,
                            total,
                            message: msg.to_string(),
                            sample_source: None,
                            sample_target: None,
                        },
                    );
                } else if let Some(rest) = line.strip_prefix("SAMPLE ") {
                    // Sample less often — same as progress throttle already
                    if last_emit.elapsed() < Duration::from_millis(400) && last_done > 1 {
                        continue;
                    }
                    if let Some((src, tgt)) = rest.split_once('\t') {
                        emit_progress(
                            &app2,
                            TranslateProgressEvent {
                                job_id: job_id.clone(),
                                phase: "translating".into(),
                                done: 0,
                                total,
                                message: String::new(),
                                sample_source: Some(src.to_string()),
                                sample_target: Some(tgt.to_string()),
                            },
                        );
                    }
                }
            }
        });
    }

    let output = job.wait(child)?;
    // Never include raw stdout in errors. It contains the game's dialogue.
    let resp: AppleTranslateResponse = serde_json::from_slice(&output.stdout)
        .map_err(|_| "Apple Translate did not return a readable translation.".to_string())?;
    if let Some(e) = resp.error {
        return Err(format!("Apple Translate: {e}"));
    }
    if !output.status.success() {
        return Err("Apple Translate helper stopped unexpectedly.".into());
    }
    if resp.translations.len() != texts.len() {
        return Err(format!(
            "Apple Translate returned {} lines, expected {}",
            resp.translations.len(),
            texts.len()
        ));
    }

    emit_progress(
        app,
        TranslateProgressEvent {
            job_id: job_id.clone(),
            phase: "done".into(),
            done: total,
            total,
            message: "Apple Translate finished".into(),
            sample_source: texts.first().cloned(),
            sample_target: resp.translations.first().cloned(),
        },
    );

    Ok(resp.translations)
    }
}

/// Quick probe: can we compile/find the helper?
pub fn apple_translate_available(app_data: &Path) -> bool {
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app_data;
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        // Available if already compiled, or if we have a swiftc to compile with
        helper_is_current(app_data) || {
            // Check if swiftc is callable
            swiftc().is_some_and(|(swiftc, _)| tool(&swiftc).arg("-version").status().is_ok_and(|s| s.success()))
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tool_tests {
    use super::*;

    /// `swiftc` on the path is only a stand-in until the tools are installed. Starting it then
    /// opens Apple's installer window.
    #[test]
    fn the_compiler_is_started_only_if_the_tools_are_there() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let no_xcode = dir.join("Xcode.app");
        // None selected, and one that has been deleted since.
        assert_eq!(swiftc_invocation(&no_xcode, None), None);
        assert_eq!(swiftc_invocation(&no_xcode, Some(&dir.join("gone"))), None);
        for (tools, bin) in [("CommandLineTools", "usr/bin"), ("Contents/Developer", "Toolchains/XcodeDefault.xctoolchain/usr/bin")] {
            let bin = dir.join(tools).join(bin);
            fs::create_dir_all(&bin).unwrap();
            assert_eq!(swiftc_invocation(&no_xcode, Some(&dir.join(tools))), None, "{tools}");
            fs::write(bin.join("swiftc"), "").unwrap();
            assert!(swiftc_invocation(&no_xcode, Some(&dir.join(tools))).is_some(), "{tools}");
        }
    }
}

#[cfg(test)]
mod cancellation_tests {
    use super::*;

    #[test]
    fn cancellation_targets_only_the_requested_job() {
        let first = TranslationJob::register("test-one".into()).unwrap();
        let other = TranslationJob::register("test-two".into()).unwrap();
        cancel("test-one");
        assert!(first.cancel.try_recv().is_ok());
        assert!(other.cancel.try_recv().is_err());
        drop(first);
        assert!(TranslationJob::register("test-one".into()).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn cancellation_stops_a_live_helper() {
        let job = TranslationJob::register("test-running".into()).unwrap();
        let child = tool("sleep").arg("5").stdout(Stdio::piped()).spawn().unwrap();
        let start = Instant::now();
        cancel("test-running");
        assert_eq!(job.wait(child).unwrap_err(), "Translation cancelled.");
        assert!(start.elapsed() < Duration::from_secs(3));
    }
}
