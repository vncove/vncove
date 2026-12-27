//! The programs VNCove runs for itself, such as a file manager or `codesign`.

use std::ffi::OsStr;
use std::process::Command;

/// A program that VNCove runs for itself, not a game. A release build has no console, so on
/// Windows each console program would open one of its own and take the focus from the game.
pub fn tool(program: impl AsRef<OsStr>) -> Command {
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The only starts that don't go through `tool`: games, and code that isn't on Windows.
    const OTHERS: &[(&str, &str)] = &[
        ("tool.rs", "let mut command = Command::new(program);"),
        ("containment/linux.rs", "let out = Command::new(bwrap().ok_or(NO_BWRAP)?)"),
        ("containment/linux.rs", "let mut cmd = Command::new(bwrap);"),
        ("containment/macos.rs", "let mut cmd = Command::new(&job.program);"),
        ("cores/host/process.rs", "Command::new(start.program)"),
        ("cores/host/process.rs", "let mut cmd = Command::new(&wine);"),
    ];

    #[test]
    fn every_helper_program_starts_without_a_window() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut found = vec![];
        for file in walkdir::WalkDir::new(&src).into_iter().map(Result::unwrap).filter(|f| f.path().extension().is_some_and(|e| e == "rs")) {
            let name = file.path().strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            if name.ends_with("tests.rs") || name.contains("/tests/") {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).unwrap();
                    let app = text.split("\nmod tests {").next().unwrap();
            found.extend(app.lines().filter(|l| l.contains("Command::new(")).map(|l| (name.clone(), l.trim().to_string())));
        }
        let mut expected: Vec<_> = OTHERS.iter().map(|(file, line)| (file.to_string(), line.to_string())).collect();
        found.sort();
        expected.sort();
        assert_eq!(found, expected, "start helper programs with `tool`");
    }
}
