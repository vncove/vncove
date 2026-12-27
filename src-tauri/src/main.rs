// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // A sandboxed game may start this program too, but only to have its text read aloud.
    tauri_app_lib::containment::refuse_inside();
    // A sandboxed game is started by a second copy of VNCove. See `containment::supervisor`.
    if tauri_app_lib::containment::supervisor::run_if_requested() {
        return;
    }
    tauri_app_lib::run()
}
