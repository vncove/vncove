//! What the interface can call: the reader's choices, and the actions whose result is counted.
//! A counted action does what it did before and returns the same.

use std::collections::HashSet;
use std::str::FromStr;

use serde::Serialize;
use serde_json::Value;
use tauri::{AppHandle, State};

use super::code::code_for;
use super::message::{is_script_place, Code, Crash, Event, Fault, Feature, MAX_TRACE, OUTSIDE};
use super::store::Choices;
use super::{count, Problem, TELEMETRY};
use crate::db::Game;
use crate::engine::Engine;
use crate::{sandbox, saves, security, AppState};
use crate::{BatchImportRequest, BatchImportSummary, CommitImportRequest, LaunchResult, UpdateInstallRequest};

/// What Settings shows.
#[derive(Debug, Default, Serialize)]
pub struct Reports {
    crash: bool,
    usage: bool,
    /// Every message as it is or was sent, oldest first.
    waiting: Vec<Value>,
    sent: Vec<Value>,
    contacted: bool,
    deletion_waiting: bool,
    /// Whether this build of VNCove sends anything at all.
    sends: bool,
}

#[tauri::command]
pub fn get_reports() -> Reports {
    let Some(telemetry) = TELEMETRY.get() else { return Reports::default() };
    let seen = telemetry.store.overview();
    Reports {
        crash: seen.choices.crash,
        usage: seen.choices.usage,
        waiting: seen.waiting,
        sent: seen.sent,
        contacted: seen.contacted,
        deletion_waiting: seen.deletion_waiting,
        sends: telemetry.sends,
    }
}

const NOT_SAVED: &str = "VNCove couldn’t save this choice. Nothing is sent until it can.";

#[tauri::command]
pub fn choose_reports(crash: bool, usage: bool) -> Result<Reports, String> {
    let telemetry = TELEMETRY.get().ok_or(NOT_SAVED)?;
    telemetry.choose(Choices { crash, usage }).map_err(|_| NOT_SAVED)?;
    Ok(get_reports())
}

/// Turn both off, forget everything here, and ask for what was sent to be deleted.
#[tauri::command]
pub fn delete_report_data() -> Result<Reports, String> {
    let telemetry = TELEMETRY.get().ok_or("Reports aren’t available.")?;
    telemetry.delete().map_err(|_| "VNCove couldn’t delete the data. Try again.")?;
    Ok(get_reports())
}

#[tauri::command]
pub fn get_problem() -> Option<Problem> {
    TELEMETRY.get().map(|telemetry| telemetry.problem())
}

/// The reader answered the question about the last unexpected close.
#[tauri::command]
pub fn answer_unexpected_close() {
    if let Some(telemetry) = TELEMETRY.get() {
        *super::lock(&telemetry.before) = Default::default();
    }
}

#[tauri::command]
pub fn count_feature(feature: Feature) {
    count(Event::FeatureOpened(feature));
}

/// An error in the interface. `places` are `assets/file.js:line:column`, innermost first.
#[tauri::command]
pub fn note_interface_error(fault: Fault, places: Vec<String>, app: AppHandle) {
    let Some(telemetry) = TELEMETRY.get() else { return };
    let files: HashSet<String> =
        app.asset_resolver().iter().map(|(name, _)| name.trim_start_matches('/').to_string()).collect();
    telemetry.note(interface_crash(fault, places, |file| files.contains(file)));
}

/// Only places in files that VNCove itself came with.
fn interface_crash(fault: Fault, places: Vec<String>, is_ours: impl Fn(&str) -> bool) -> Crash {
    let ours = |place: &String| is_script_place(place) && place.split(':').next().is_some_and(&is_ours);
    let trace: Vec<String> = places.into_iter().filter(ours).take(MAX_TRACE).collect();
    Crash { fault, place: trace.first().cloned().unwrap_or_else(|| OUTSIDE.into()), trace }
}

/// One of the engines VNCove knows, never a name from elsewhere.
fn engine(name: &str) -> &'static str {
    Engine::from_str(name).unwrap_or(Engine::Other).as_str()
}

fn end<T>(result: &Result<T, String>) -> Result<(), Code> {
    result.as_ref().map(|_| ()).map_err(|error| code_for(error))
}

fn title(state: &State<AppState>, id: &str) -> Option<Game> {
    crate::history_game(state, id).ok()
}

/// What to count for an attempt to open a title. A question to the reader isn't a result.
fn launch_events(game: &Game, result: &Result<LaunchResult, String>) -> Vec<Event> {
    let engine = engine(&game.engine);
    let end = match result {
        Err(e) if e == security::approval::NEEDS_APPROVAL || e.starts_with(sandbox::SAVES_LEFT_BEHIND) => return Vec::new(),
        // A second click while the title was opening.
        Ok(opened) if opened.program.is_empty() => return Vec::new(),
        Ok(opened) if opened.confirmed || opened.soft_confirm => Ok(()),
        Ok(_) => Err(Code::NotConfirmed),
        Err(error) => Err(code_for(error)),
    };
    let sandbox = match end {
        _ if !game.sandboxed => None,
        Ok(()) => Some(Ok(())),
        Err(Code::SandboxStart | Code::SandboxFolder) => Some(end),
        // It failed for another reason, so nothing is known about the sandbox.
        Err(_) => None,
    };
    let sandbox = sandbox.map(|end| Event::Sandbox(engine, end));
    std::iter::once(Event::Launch(engine, end)).chain(sandbox).collect()
}

/// One message for each different result, so that it doesn't tell how many titles there were.
fn batch_events(engines: &[(String, String)], done: &BatchImportSummary) -> HashSet<Event> {
    let failed = done.failures.iter().map(|failure| {
        let named = engines.iter().find(|(path, _)| *path == failure.source_path);
        Event::Import(engine(named.map_or("other", |(_, name)| name)), Err(code_for(&failure.error)))
    });
    done.imported_games.iter().map(|game| Event::Import(engine(&game.engine), Ok(()))).chain(failed).collect()
}

#[tauri::command]
pub async fn commit_import(
    request: CommitImportRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    let expected = engine(request.engine.as_deref().unwrap_or_default());
    let result = crate::commit_import(request, app, state).await;
    count(Event::Import(result.as_ref().map_or(expected, |game| engine(&game.engine)), end(&result)));
    result
}

#[tauri::command]
pub async fn commit_batch_import(
    request: BatchImportRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BatchImportSummary, String> {
    let engines: Vec<_> = request.items.iter().map(|i| (i.source_path.clone(), i.engine.clone())).collect();
    let result = crate::commit_batch_import(request, app, state).await;
    match &result {
        Ok(done) => batch_events(&engines, done).into_iter().for_each(count),
        Err(error) => count(Event::Import("other", Err(code_for(error)))),
    }
    result
}

#[tauri::command]
pub async fn update_install(
    request: UpdateInstallRequest,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Game, String> {
    let game = title(&state, &request.game_id);
    let result = crate::update_install(request, app, state).await;
    if let Some(game) = game {
        count(Event::GameUpdate(engine(&game.engine), end(&result)));
    }
    result
}

#[tauri::command]
pub async fn launch_game(
    id: String,
    load_slot: Option<String>,
    approval: Option<String>,
    without_saves: Option<bool>,
    runtime: Option<String>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<LaunchResult, String> {
    let game = title(&state, &id);
    let result = crate::launch_game(id, load_slot, approval, without_saves, runtime, app, state).await;
    if let Some(game) = game {
        launch_events(&game, &result).into_iter().for_each(count);
    }
    result
}

#[tauri::command]
pub fn backup_save(
    game_id: String,
    save_path: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<saves::SaveSlot, String> {
    let game = title(&state, &game_id);
    let result = crate::backup_save(game_id, save_path, app, state);
    if let Some(game) = game {
        count(Event::Backup(engine(&game.engine), end(&result)));
    }
    result
}

#[tauri::command(async)]
pub fn restore_save(
    game_id: String,
    backup_path: String,
    app: AppHandle,
    state: State<AppState>,
) -> Result<(), String> {
    let game = title(&state, &game_id);
    let result = crate::restore_save(game_id, backup_path, app, state);
    if let Some(game) = game {
        count(Event::Restore(engine(&game.engine), end(&result)));
    }
    result
}

#[tauri::command]
pub async fn save_history(
    game_id: String,
    action: String,
    moment: Option<i64>,
    index: Option<usize>,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<saves::history::Listing, String> {
    let game = title(&state, &game_id);
    let result = crate::save_history(game_id, action.clone(), moment, index, app, state).await;
    if let Some(game) = game {
        history_event(&action, engine(&game.engine), end(&result)).into_iter().for_each(count);
    }
    result
}

/// Save History also lists and pins, which isn't counted.
fn history_event(action: &str, engine: &'static str, end: Result<(), Code>) -> Option<Event> {
    match action {
        "capture" => Some(Event::Backup(engine, end)),
        "undo" | "copy" | "restore" | "progress" => Some(Event::Restore(engine, end)),
        _ => None,
    }
}

#[tauri::command(async)]
pub fn toggle_game_sandbox(
    game_id: String,
    enabled: bool,
    app: AppHandle,
    state: State<AppState>,
) -> Result<Game, String> {
    let was_on = title(&state, &game_id).is_some_and(|game| game.sandboxed);
    let result = crate::toggle_game_sandbox(game_id, enabled, app, state);
    if let (Ok(game), true, false) = (&result, was_on, enabled) {
        count(Event::SandboxOff(engine(&game.engine)));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::super::tests::game;
    use super::*;

    fn opened(confirmed: bool, soft_confirm: bool, program: &str) -> Result<LaunchResult, String> {
        Ok(LaunchResult { pid: Some(1), program: program.into(), confirmed, soft_confirm, message: String::new() })
    }

    #[test]
    fn a_launch_is_counted_by_how_it_ended() {
        let sandboxed = Game { sandboxed: true, ..game("renpy") };
        let open = Game { sandboxed: false, ..game("Secret Garden Engine") };
        let started = Event::Sandbox("renpy", Ok(()));
        let sandbox_failed = Err(format!("The sandbox couldn’t start, so this title wasn’t opened. {}", "It took too long."));
        for (game, result, events) in [
            (&sandboxed, opened(true, false, "renpy"), vec![Event::Launch("renpy", Ok(())), started.clone()]),
            (&sandboxed, opened(false, true, "renpy"), vec![Event::Launch("renpy", Ok(())), started]),
            (&sandboxed, opened(false, false, "renpy"), vec![Event::Launch("renpy", Err(Code::NotConfirmed))]),
            (&sandboxed, opened(true, true, ""), vec![]),
            (&sandboxed, Err("NEEDS_APPROVAL".into()), vec![]),
            (&sandboxed, Err("SAVES_LEFT_BEHIND: /Users/ana/Secret Garden".into()), vec![]),
            (
                &sandboxed,
                sandbox_failed,
                vec![Event::Launch("renpy", Err(Code::SandboxStart)), Event::Sandbox("renpy", Err(Code::SandboxStart))],
            ),
            (&open, opened(true, false, "x"), vec![Event::Launch("other", Ok(()))]),
            (&open, Err("Secret Garden".into()), vec![Event::Launch("other", Err(Code::Other))]),
        ] {
            assert_eq!(launch_events(game, &result), events, "{result:?}");
        }
    }

    #[test]
    fn a_batch_does_not_tell_how_many_titles_there_were() {
        let failure = |path: &str| crate::BatchImportFailure {
            source_path: path.into(),
            title: "Secret Garden".into(),
            error: "Source not found: /Users/ana/Secret Garden".into(),
        };
        let done = BatchImportSummary {
            imported_games: vec![game("renpy"), game("renpy"), game("unity")],
            failures: vec![failure("a"), failure("a"), failure("b")],
            cancelled: false,
            vndb_enrichment_started: false,
        };
        let engines = [("a".to_string(), "godot".to_string()), ("b".into(), "Ana's engine".into())];
        let expected = [
            Event::Import("renpy", Ok(())),
            Event::Import("unity", Ok(())),
            Event::Import("godot", Err(Code::NotFound)),
            Event::Import("other", Err(Code::NotFound)),
        ];
        assert_eq!(batch_events(&engines, &done), expected.into());
    }

    #[test]
    fn save_history_counts_only_copies_and_restores() {
        assert_eq!(history_event("capture", "renpy", Ok(())), Some(Event::Backup("renpy", Ok(()))));
        for action in ["undo", "copy", "restore", "progress"] {
            let failed = Err(Code::GameRunning);
            assert_eq!(history_event(action, "renpy", failed), Some(Event::Restore("renpy", failed)));
        }
        assert_eq!(history_event("list", "renpy", Ok(())), None);
        assert_eq!(history_event("pin", "renpy", Ok(())), None);
    }

    #[test]
    fn an_interface_error_names_only_our_own_files() {
        let places = ["assets/index-a.js:1:2", "assets/ana.js:1:2", "https://x/assets/index-a.js:1:1", "assets/index-a.js:3:4"];
        let crash = interface_crash(Fault::TypeError, places.map(String::from).to_vec(), |file| file == "assets/index-a.js");
        assert_eq!(crash.place, "assets/index-a.js:1:2");
        assert_eq!(crash.trace, ["assets/index-a.js:1:2", "assets/index-a.js:3:4"]);
        let crash = interface_crash(Fault::Error, vec!["Secret Garden".into()], |_| true);
        assert_eq!((crash.place.as_str(), crash.trace.len()), (OUTSIDE, 0));
    }
}
