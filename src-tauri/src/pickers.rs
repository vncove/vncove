//! The system's own dialogs for choosing files and folders.
//!
//! On Linux the dialog is shown by the main thread, and whoever asked waits for the answer. A
//! plain command runs on that same thread, so it would wait for itself and freeze VNCove for good.
//! These commands therefore run elsewhere, except on macOS, which only shows a dialog from there.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::WebviewWindow;

/// Show a dialog, unless one is open already. A second click on the same button then does nothing,
/// as if its dialog had been cancelled.
fn one_at_a_time<T>(pick: impl FnOnce() -> Option<T>) -> Option<T> {
    static OPEN: AtomicBool = AtomicBool::new(false);
    /// Also when the dialog panics.
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            OPEN.store(false, Ordering::SeqCst);
        }
    }
    if OPEN.swap(true, Ordering::SeqCst) {
        return None;
    }
    let _close = Close;
    pick()
}

/// Show a dialog that stays in front of VNCove's window. macOS keeps it in front by itself.
#[cfg_attr(target_os = "macos", allow(unused_variables))]
fn pick<T>(window: &WebviewWindow, how: impl FnOnce(rfd::FileDialog) -> Option<T>) -> Option<T> {
    one_at_a_time(|| {
        let dialog = rfd::FileDialog::new();
        #[cfg(not(target_os = "macos"))]
        let dialog = dialog.set_parent(window);
        how(dialog)
    })
}

fn text(path: std::path::PathBuf) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_game_source(window: WebviewWindow) -> Option<String> {
    #[cfg(target_os = "macos")]
    let how = |dialog: rfd::FileDialog| {
        dialog
            .set_title("Choose a game folder or zip")
            .add_filter("Game folder or zip", &["zip", "app"])
            .pick_file_or_folder()
    };
    #[cfg(not(target_os = "macos"))]
    let how = |dialog: rfd::FileDialog| {
        dialog
            .set_title("Choose a game zip or launcher")
            .add_filter("Game zip or launcher", &["zip", "exe", "sh", "x86_64", "AppImage"])
            .pick_file()
    };
    pick(&window, how).map(text)
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_game_folder(window: WebviewWindow) -> Option<String> {
    pick(&window, |dialog| dialog.set_title("Choose a game folder").pick_folder()).map(text)
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_sync_folder(window: WebviewWindow) -> Option<String> {
    pick(&window, |dialog| dialog.set_title("Choose a sync folder").pick_folder()).map(text)
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_library_folder(window: WebviewWindow) -> Option<String> {
    pick(&window, |dialog| dialog.set_title("Select library folder").set_can_create_directories(true).pick_folder())
        .map(text)
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_batch_zips(window: WebviewWindow) -> Vec<String> {
    let how = |dialog: rfd::FileDialog| {
        dialog.set_title("Choose ZIP archives to import").add_filter("ZIP archives", &["zip"]).pick_files()
    };
    pick(&window, how).unwrap_or_default().into_iter().map(text).collect()
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_renpy_sdk_folder(window: WebviewWindow) -> Result<Option<String>, String> {
    let picked = pick(&window, |dialog| dialog.set_title("Choose a Ren'Py SDK folder").pick_folder());
    // Reject an unusable folder before the UI asks to copy it.
    if let Some(path) = &picked {
        crate::renpy_sdk::validate_sdk_source(path)?;
    }
    Ok(picked.map(text))
}

/// What a single file is wanted for.
#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wanted {
    Font,
    Progress,
    TranslationMap,
}

#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_file(window: WebviewWindow, wanted: Wanted) -> Option<String> {
    let (title, name, endings): (_, _, &[&str]) = match wanted {
        Wanted::Font => ("Choose a font", "Fonts", &["ttf", "otf", "ttc", "otc"]),
        Wanted::Progress => ("Import progress zip", "Zip archive", &["zip"]),
        Wanted::TranslationMap => ("Choose a translation map", "JSON map", &["json"]),
    };
    pick(&window, |dialog| dialog.set_title(title).add_filter(name, endings).pick_file()).map(text)
}

/// Where to save an export. `name` is the suggestion.
#[cfg_attr(target_os = "macos", tauri::command)]
#[cfg_attr(not(target_os = "macos"), tauri::command(async))]
pub fn pick_export_file(window: WebviewWindow, name: String) -> Option<String> {
    let how = |dialog: rfd::FileDialog| {
        dialog.set_title("Export progress").set_file_name(name).add_filter("Zip archive", &["zip"]).save_file()
    };
    pick(&window, how).map(text)
}

#[cfg(test)]
mod tests {
    use super::one_at_a_time;
    use std::path::Path;

    /// In one test, because they share the one guard.
    #[test]
    fn only_one_dialog_is_open_at_a_time() {
        // A second click, on another thread or while the first dialog runs the main one.
        let first = one_at_a_time(|| {
            let other = || one_at_a_time(|| -> Option<&str> { panic!("a second dialog opened") });
            assert_eq!(std::thread::spawn(other).join().unwrap(), None);
            assert_eq!(other(), None);
            // Being refused doesn't free the way for a third.
            assert_eq!(other(), None);
            Some("picked")
        });
        assert_eq!(first, Some("picked"));
        assert_eq!(one_at_a_time(|| None::<&str>), None, "cancelled");
        assert!(std::panic::catch_unwind(|| one_at_a_time(|| -> Option<&str> { panic!("no dialog") })).is_err());
        assert_eq!(one_at_a_time(|| Some("again")), Some("again"));
    }

    /// The plugin's own dialogs don't know about VNCove's, so the interface may only ask questions with it.
    #[test]
    fn the_interface_has_no_other_file_dialogs() {
        let allowed = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities/default.json")).unwrap();
        let allowed: serde_json::Value = serde_json::from_str(&allowed).unwrap();
        let dialogs: Vec<_> = allowed["permissions"].as_array().unwrap().iter()
            .filter_map(|p| p.as_str().or(p["identifier"].as_str()))
            .filter(|p| p.starts_with("dialog:"))
            .collect();
        assert_eq!(dialogs, ["dialog:allow-message"]);
    }

    #[test]
    fn no_dialog_is_opened_on_the_main_thread_of_linux_or_windows() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        for file in walkdir::WalkDir::new(&src).into_iter().map(Result::unwrap).filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let text = std::fs::read_to_string(file.path()).unwrap();
            if file.file_name() != "pickers.rs" {
                assert!(!text.contains("rfd::"), "{}: open dialogs in pickers.rs", file.path().display());
                continue;
            }
            let commands = text.split("\nmod tests {").next().unwrap().split("\npub fn ").collect::<Vec<_>>();
            for pair in commands.windows(2) {
                let async_elsewhere = "#[cfg_attr(not(target_os = \"macos\"), tauri::command(async))]";
                assert!(pair[0].strip_suffix('\r').unwrap_or(pair[0]).ends_with(async_elsewhere), "{}", pair[1].lines().next().unwrap());
            }
            assert_eq!(commands.len(), 9);
        }
    }
}
