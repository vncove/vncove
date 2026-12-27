//! Launch a game folder through VNCove's real launch code, without the app window.
//!
//! `cargo run --example contained_launch -- <game folder> <disposable app data folder> [options]`
//! Options: `--engine renpy`, `--sdk <folder>`, `--network`, `--slot 1-1`, `--no-sandbox`.
//! Prints the game's process ID. Never point it at your real VNCove folder.
#![allow(clippy::disallowed_methods, reason = "makes and checks its own files")]

use tauri_app_lib::{containment::supervisor, db, launch_plan::LaunchPlan};

fn main() {
    if supervisor::run_if_requested() {
        return;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, app_data, options @ ..] = &args[..] else { panic!("usage: <game> <app data> [options]") };
    let value = |name: &str| options.iter().position(|o| o == name).and_then(|i| options.get(i + 1)).cloned();
    let flag = |name: &str| options.iter().any(|o| o == name);

    let game: db::Game = serde_json::from_value(serde_json::json!({
        "id": "contained-launch",
        "title": "Contained launch",
        "engine": value("--engine").unwrap_or_else(|| "renpy".into()),
        "path": path,
        "status": "unread",
        "dev_status": "completed",
        "date_added": "",
        "play_time_secs": 0,
        "sandboxed": !flag("--no-sandbox"),
        "block_network": !flag("--network"),
        "pinned_runtime": value("--sdk"),
    }))
    .expect("a complete title");
    match LaunchPlan::new(&game, app_data.as_ref(), value("--slot")).and_then(LaunchPlan::start) {
        Ok(started) => println!("started {} {}", started.pid.unwrap_or(0), started.program),
        Err(why) => {
            println!("not started: {why}");
            std::process::exit(1);
        }
    }
}
