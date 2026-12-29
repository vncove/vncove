//! Turns an error into one of a few fixed words. The text itself often holds paths and titles, so
//! it goes in here and never comes out.

use super::message::Code;

/// The first line whose words are in the text decides. Written in lower case, with `'` for `’`.
const SIGNS: &[(&[&str], Code)] = &[
    (&["sandbox couldn't start", "didn't confirm that the sandbox", "bubblewrap", "appcontainer", "no sandbox for this system"], Code::SandboxStart),
    (&["wine games can't", "needs wine", "wine or crossover"], Code::NeedsWine),
    (&["can't be sandboxed", "can't sandbox", "folder of its own", "choose a game folder that does not contain"], Code::SandboxFolder),
    (&["no space left", "not enough space", "enough free space", "disk full", "os error 28)", "os error 112)"], Code::DiskFull),
    (&["read-only file system", "os error 30)", "os error 19)"], Code::ReadOnly),
    (&["permission denied", "access is denied", "operation not permitted", "os error 1)", "os error 5)", "os error 13)"], Code::Permission),
    (&["close the game", "close this game", "is running", "still running"], Code::GameRunning),
    (&["engine. check the selected build", "same game engine"], Code::WrongEngine),
    (&["install a ren'py runtime", "register a windows ren'py", "runtime is incomplete", "ren'py sdk", "sdk for ren'py"], Code::NoRuntime),
    (&["couldn't find a windows executable", "couldn't find a launcher", "couldn't find a way to open", "main program"], Code::NoLauncher),
    (&["corrupt zip", "invalid zip", "failed to open zip", "unsafe zip", "archive is empty", "progress archive", "wasn't unpacked", "zip is empty", "zip is damaged", "can't open this zip", "zip has a password"], Code::BadArchive),
    (&["verification failed"], Code::NotVerified),
    (&["a link to", "a plain path", "outside the title's folders"], Code::Link),
    (&["no known save folder", "no saves", "no matching saves", "no compatible saves", "unknown save", "save folder missing"], Code::NoSaves),
    (&["too many", "too large", "too much", "far more than"], Code::TooLarge),
    (&["doesn't say which one", "place is unclear", "does not belong", "original save folder", "cannot determine"], Code::UnclearPlace),
    (&["changed during", "changed while", "folders changed", "removed during"], Code::Changed),
    (&["not supported", "unsupported"], Code::Unsupported),
    (&["timed out", "too long"], Code::Timeout),
    (&["database", "sqlite"], Code::Database),
    (&["cancelled", "canceled"], Code::Stopped),
    (&["not found", "no such file", "cannot find", "missing", "no_game_files", "couldn't find", "no longer exists", "returned no rows", "os error 2)", "os error 3)"], Code::NotFound),
];

pub fn code_for(error: &str) -> Code {
    let text = error.to_lowercase().replace('’', "'");
    let found = SIGNS.iter().find(|(signs, _)| signs.iter().any(|sign| text.contains(sign)));
    found.map_or(Code::Other, |(_, code)| *code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_errors_get_their_word() {
        for (text, code) in [
            ("The sandbox couldn’t start, so this title wasn’t opened. It took too long.", Code::SandboxStart),
            ("Failed to write /Users/ana/x: No space left on device (os error 28)", Code::DiskFull),
            ("Cannot back up 1-1.save: Permission denied (os error 13)", Code::Permission),
            ("Couldn’t copy: Read-only file system (os error 30)", Code::ReadOnly),
            ("Close the game first.", Code::GameRunning),
            ("The replacement does not match this title’s engine. Check the selected build.", Code::WrongEngine),
            ("Couldn’t find a launcher for this Unity game on this system.", Code::NoLauncher),
            ("This Windows game was made with Ren’Py 7.3.5. To open it on this Mac, download an SDK for Ren’Py 7 in Settings.", Code::NoRuntime),
            ("Invalid or corrupt zip: bad header", Code::BadArchive),
            ("This ZIP lists too many files to import.", Code::TooLarge),
            ("This title’s folder is missing.", Code::NotFound),
            ("No such file or directory (os error 2)", Code::NotFound),
            ("Restore verification failed. Your safety copy is in History.", Code::NotVerified),
            ("VNCove won’t use the save folder “/x”, because it’s a link to another place", Code::Link),
            ("No known save folder for this title.", Code::NoSaves),
            ("VNCove couldn’t prepare this game’s private copy. There isn’t enough free space for it.", Code::DiskFull),
            ("VNCove couldn’t prepare this game’s private copy. Close the game first.", Code::GameRunning),
            ("VNCove can’t open this ZIP. Extract it yourself and choose the folder instead.", Code::BadArchive),
            ("This ZIP has a password. Extract it yourself and choose the folder instead.", Code::BadArchive),
            ("GAME_MISSING", Code::NotFound),
            ("NO_GAME_FILES", Code::NotFound),
            ("Something new", Code::Other),
            ("", Code::Other),
        ] {
            assert_eq!(code_for(text), code, "{text}");
        }
    }
}
