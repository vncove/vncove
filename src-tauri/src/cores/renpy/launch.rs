use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[allow(unused_imports)]
use crate::cores::host::{
    ensure_executable, find_app_bundles, find_windows_exe, launch_windows_exe_on_host,
    open_macos_app, spawn, spawn_own, SpawnedProcess, Start,
};
#[cfg(target_os = "macos")]
use crate::containment::Containment;
use crate::cores::{FeatureOpts, LaunchCtx};
use crate::game_files::{is_mac_leftover, GameFiles};

pub fn launch(ctx: &LaunchCtx<'_>) -> Result<SpawnedProcess, String> {
    let game_path = ctx.game_path;
    #[allow(unused_variables, reason = "not every system looks for the same launchers")]
    let files = GameFiles::title(game_path);

    // Apply or clean up Ren'Py drop-in tweaks script
    apply_tweaks(game_path, ctx.opts.tweaks.as_deref());

    let mut merged = ctx.env.cloned().unwrap_or_default();
    for (k, v) in RenPyCoreLaunch::env_from_opts(&ctx.opts) {
        merged.insert(k, v);
    }
    // slot load again if not already
    if let Some(ref slot) = ctx.opts.load_slot {
        if !slot.is_empty() {
            merged.insert("RENPY_AUTO_LOAD".into(), slot.clone());
        }
    }
    let ctx = &LaunchCtx {
        game_path,
        env: Some(&merged),
        containment: ctx.containment,
        opts: ctx.opts.clone(),
    };

    if let Some(sdk) = ctx.opts.pinned_runtime.as_ref() {
        if let Some(launcher) = crate::renpy_sdk::find_launcher(sdk) {
            return launch_sdk(ctx, sdk, &launcher);
        }
        return Err(format!(
            "Ren'Py SDK not found or incomplete: {}",
            sdk.display()
        ));
    }

    let launch_matched_sdk = || {
        let sdk = ctx.opts.auto_matched_sdk.as_ref()?;
        let launcher = crate::renpy_sdk::find_launcher(sdk)?;
        Some(launch_sdk(ctx, sdk, &launcher))
    };

    #[cfg(target_os = "macos")]
    {
        let apps = find_app_bundles(game_path);
        if let Some(app) = apps.first() {
            return open_macos_app(ctx, app, &[]);
        }

        let sh_path = game_path.join("renpy.sh");
        if files.is_file(&sh_path) {
            ensure_executable(&files, &sh_path);
            return spawn_own(ctx, &sh_path, &[], game_path);
        }

        let windows_build = find_windows_exe(game_path).is_some();
        if let Some(result) = launch_matched_sdk() {
            // Wine is the last resort, and never for a sandboxed title.
            if result.is_ok() || !windows_build || matches!(ctx.containment, Containment::On(_)) {
                return result;
            }
        }
        if windows_build {
            return Err("WINDOWS_ONLY".into());
        }

        Err("Couldn’t find a way to open this Ren'Py title.".into())
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(mut exe) = find_windows_exe(game_path) {
            if let crate::containment::Containment::On(_) = ctx.containment {
                exe = behind_starter(&files, &exe);
            }
            return spawn_own(ctx, &exe, &[], game_path);
        }
        if let Some(result) = launch_matched_sdk() {
            return result;
        }
        if !find_app_bundles(game_path).is_empty() || files.is_dir(&game_path.join("game")) {
            return Err("MAC_ONLY".into());
        }
        Err("Couldn’t find a Windows executable for this Ren'Py title.".into())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        if let Some(script) = linux_launcher(game_path, std::env::consts::ARCH) {
            ensure_executable(&files, &script);
            return spawn_own(ctx, &script, &[], script.parent().unwrap_or(game_path));
        }
        launch_matched_sdk().unwrap_or_else(|| {
            Err("This Ren'Py title has no Linux version for this computer. Install a Ren'Py runtime in Settings → Ren’Py engine versions to play it.".into())
        })
    }
}

/// Write or remove VNCove's tweaks script. Does nothing when it is already right.
pub fn apply_tweaks(game_path: &Path, tweaks_json: Option<&str>) {
    if let Some(tweaks) = tweaks_json.and_then(|json| serde_json::from_str(json).ok()) {
        let _ = super::tweaks::apply_tweaks(game_path, &tweaks);
    }
}

/// In older versions, such as 6.99, the program beside `game` only starts the one of the same name in `lib`.
/// Both can only be loaded at one address, and Windows refuses to start such a program from inside
/// a sandbox. So VNCove starts the second one itself.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn behind_starter(files: &GameFiles, starter: &Path) -> PathBuf {
    let program = starter.file_name().map(|name| starter.with_file_name("lib").join("windows-i686").join(name));
    program.filter(|program| files.is_file(program)).unwrap_or_else(|| starter.to_path_buf())
}

/// The script that starts a Ren'Py build on Linux. Published builds name it after the game, so
/// it is recognized by the `.py` or `.exe` of the same name that Ren'Py ships next to it, never
/// by being the only script around. A build without Linux files for this processor has none,
/// even if the script is there.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn linux_launcher(game_path: &Path, arch: &str) -> Option<PathBuf> {
    let root = super::project::find_project_root(game_path).unwrap_or_else(|_| game_path.to_path_buf());
    let files = GameFiles::title(game_path);
    let runtime = [format!("py3-linux-{arch}"), format!("py2-linux-{arch}"), format!("linux-{arch}")]
        .iter()
        .map(|name| root.join("lib").join(name))
        .find(|dir| files.is_dir(dir))?;
    let usable = |script: &Path| {
        let Some(name) = script.file_stem() else { return false };
        files.is_file(script)
            && !is_mac_leftover(script)
            && [name, "renpy".as_ref(), "python".as_ref()].iter().any(|exe| files.is_file(&runtime.join(exe)))
    };
    let own = root.join("renpy.sh");
    if usable(&own) {
        return Some(own);
    }
    let mut scripts: Vec<PathBuf> = files
        .items(&root)
        .iter()
        .map(|item| item.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("sh")) && usable(p))
        .collect();
    scripts.sort();
    ["py", "exe"]
        .iter()
        .find_map(|ext| scripts.iter().find(|s| files.is_file(&s.with_extension(ext))))
        .cloned()
}

/// Helper so env merge can share with EngineCore::launch_env_extras without circular import.
struct RenPyCoreLaunch;
impl RenPyCoreLaunch {
    fn env_from_opts(opts: &FeatureOpts) -> HashMap<String, String> {
        let mut m = HashMap::new();
        if opts.a11y_tts {
            m.insert("RENPY_SELF_VOICING".into(), "1".into());
        }
        if let Some(ref tweaks_json) = opts.tweaks {
            if let Ok(tw) = serde_json::from_str::<super::tweaks::RenpyTweaks>(tweaks_json) {
                for (k, v) in super::tweaks::build_env_vars(&tw) {
                    m.insert(k, v);
                }
            }
        }
        m
    }
}

fn launch_sdk(ctx: &LaunchCtx<'_>, sdk: &Path, launcher: &Path) -> Result<SpawnedProcess, String> {
    let resolved = super::project::find_project_root(ctx.game_path)
        .unwrap_or_else(|_| ctx.game_path.to_path_buf());
    let base = resolved.to_string_lossy().into_owned();
    // The reader's own runtime, not the game's.
    let runtime = GameFiles::title(sdk);
    let program = if launcher.extension().and_then(|e| e.to_str()) == Some("app") {
        if !cfg!(target_os = "macos") {
            return Err("macOS .app SDK only works on macOS".into());
        }
        crate::cores::host::app_bundle_executable(&runtime, launcher)
            .ok_or("This Ren'Py runtime is incomplete. Install it again in Settings → Ren’Py engine versions.")?
    } else {
        launcher.to_path_buf()
    };
    ensure_executable(&runtime, &program);
    spawn(ctx, Start { program: &program, args: &[&base], cwd: &resolved, runtime: Some(sdk) })
}

/// Try Wine for a Windows build when native launch and SDK rehosting are unavailable.
///
/// Launch order (Spark model):
/// 1. Manual pinned runtime (if `opts.pinned_runtime` set) — handled inside `launch()`.
/// 2. Native bundled launcher (.app, renpy.sh) — handled inside `launch()`.
/// 3. Auto-matched host SDK (Spark-style rehost) — handled inside `launch()`.
/// 4. Wine .exe — last resort.
pub fn launch_or_wine(ctx: &LaunchCtx<'_>) -> Result<SpawnedProcess, String> {
    match launch(ctx) {
        Ok(s) => Ok(s),
        Err(e) if e == "MAC_ONLY" => {
            Err("This Ren'Py title is a Mac build. Register a Windows Ren'Py SDK in Settings → Ren’Py engine versions to run it natively on Windows.".into())
        }
        Err(e) if e == "WINDOWS_ONLY" => {
            let exe = find_windows_exe(ctx.game_path)
                .ok_or_else(|| "Windows executable not found.".to_string())?;
            match launch_windows_exe_on_host(ctx, &exe) {
                Ok(s) => Ok(s),
                Err(err) => Err(format!(
                    "{err}\nTip: You can also download a native Ren'Py runtime in Settings → Ren’Py engine versions to run Windows Ren'Py titles natively on Mac without Wine."
                )),
            }
        }
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A published build named after its game, with these runtime folders.
    fn build(files: &[&str]) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("game")).unwrap();
        for file in files {
            let path = dir.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        dir
    }

    #[test]
    fn a_launcher_named_after_the_game_is_found() {
        for runtime in ["lib/py3-linux-x86_64/Lantern", "lib/linux-x86_64/Lantern", "lib/py2-linux-x86_64/renpy"] {
            let dir = build(&["Lantern.sh", "Lantern.py", "Lantern.exe", runtime]);
            assert_eq!(linux_launcher(dir.path(), "x86_64"), Some(dir.path().join("Lantern.sh")), "{runtime}");
        }
    }

    #[test]
    fn the_program_behind_an_old_starter_is_found() {
        let program = |files: &[&str]| {
            let dir = build(files);
            let found = behind_starter(&GameFiles::title(dir.path()), &dir.path().join("Title.exe"));
            found.strip_prefix(dir.path()).unwrap().to_str().unwrap().replace('\\', "/")
        };
        // Ren'Py 6.99 and 7.4.
        assert_eq!(program(&["Title.exe", "Title.py", "lib/windows-i686/Title.exe", "lib/windows-i686/python.exe"]), "lib/windows-i686/Title.exe");
        assert_eq!(program(&["Title.exe", "Title-32.exe", "lib/windows-i686/pythonw.exe"]), "Title.exe");
    }

    #[test]
    fn a_launcher_without_files_for_this_computer_is_not_used() {
        // Some builds have the script, but only Windows files.
        let dir = build(&["Title.sh", "Title.py", "lib/py3-windows-x86_64/Title.exe"]);
        assert_eq!(linux_launcher(dir.path(), "x86_64"), None);
        let dir = build(&["Title.sh", "Title.py", "lib/py3-linux-x86_64/Title"]);
        assert_eq!(linux_launcher(dir.path(), "aarch64"), None);
    }

    #[test]
    fn other_scripts_are_never_run() {
        let runtime = "lib/py3-linux-x86_64/renpy";
        let dir = build(&["install.sh", runtime]);
        assert_eq!(linux_launcher(dir.path(), "x86_64"), None);
        let dir = build(&["aaa.sh", "Title.sh", "Title.exe", "zzz.sh", runtime]);
        assert_eq!(linux_launcher(dir.path(), "x86_64"), Some(dir.path().join("Title.sh")));
        let dir = build(&["aaa.sh", "aaa.exe", "Title.sh", "Title.py", runtime]);
        assert_eq!(linux_launcher(dir.path(), "x86_64"), Some(dir.path().join("Title.sh")));
    }

    #[test]
    fn the_files_macos_leaves_beside_others_are_never_run() {
        let runtime = "lib/py3-linux-x86_64/renpy";
        let own = ["Title.sh", "Title.py", "Title.exe"];
        let left = ["._Title.sh", "._Title.py", "._Title.exe"];
        let dir = build(&[&own[..], &left[..], &[runtime]].concat());
        assert_eq!(linux_launcher(dir.path(), "x86_64"), Some(dir.path().join("Title.sh")));
        assert_eq!(find_windows_exe(dir.path()), Some(dir.path().join("Title.exe")));
        let dir = build(&[&left[..], &[runtime]].concat());
        assert_eq!(linux_launcher(dir.path(), "x86_64"), None);
        assert_eq!(find_windows_exe(dir.path()), None);
    }
}
