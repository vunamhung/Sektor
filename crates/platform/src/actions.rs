//! OS shell and desktop actions (trash, reveal, terminal, Quick Look, dialogs, system settings).

use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
use std::process::{Command, Stdio};

use sektor_core::CoreError;

/// Moves `path` to the OS trash / recycle bin.
pub fn move_to_trash(path: &Path) -> Result<(), CoreError> {
    trash::delete(path)
        .map_err(|err| CoreError::Platform(format!("move to trash {}: {err}", path.display())))
}

/// Empties the OS trash via Finder on macOS.
pub fn empty_trash() -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        let output = run_osascript("tell application \"Finder\" to empty trash")?;
        if output.status.success() {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = stderr.trim();
        let lowered = detail.to_ascii_lowercase();
        if detail.contains("-128") || lowered.contains("user canceled") {
            return Err(CoreError::Platform(
                "empty trash canceled by user".to_owned(),
            ));
        }
        if detail.contains("-1743") || lowered.contains("not authorized") {
            return Err(CoreError::Platform(format!(
                "empty trash denied (grant Automation access to Finder): {detail}"
            )));
        }
        let reason = if detail.is_empty() {
            "Finder returned an error"
        } else {
            detail
        };
        Err(CoreError::Platform(format!("empty trash failed: {reason}")))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(CoreError::Platform(
            "Empty Trash is currently supported on macOS; empty it from your file manager"
                .to_owned(),
        ))
    }
}

/// Opens a native terminal window rooted at `path` (or its parent directory when `path` is a file).
pub fn open_in_terminal(path: &Path) -> Result<(), CoreError> {
    let dir = resolve_terminal_dir(path)?;

    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.args(["-a", "Terminal"]).arg(dir);
        spawn_detached(&mut cmd, "open Terminal", dir)
    }
    #[cfg(target_os = "linux")]
    {
        let mut term = Command::new("x-terminal-emulator");
        term.current_dir(dir);
        if spawn_detached(&mut term, "x-terminal-emulator", dir).is_ok() {
            return Ok(());
        }
        let mut fallback_cmd = Command::new("xdg-open");
        fallback_cmd.arg(dir);
        spawn_detached(&mut fallback_cmd, "xdg-open", dir)
    }
    #[cfg(target_os = "windows")]
    {
        // Pass `dir` via OS `current_dir` rather than `cmd /C` args to avoid shell metacharacter parsing.
        let mut cmd = Command::new("cmd");
        cmd.current_dir(dir).args(["/C", "start", "", "cmd"]);
        spawn_detached(&mut cmd, "launch cmd", dir)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = dir;
        Err(CoreError::Platform(
            "open in terminal is unsupported on this platform".to_owned(),
        ))
    }
}

/// Reveals `path` in the native OS file manager (Finder, Explorer, or default Linux opener).
pub fn reveal_in_file_manager(path: &Path) -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        run_status("open", &["-R"], path)
    }
    #[cfg(target_os = "linux")]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        run_status("xdg-open", &[], target)
    }
    #[cfg(target_os = "windows")]
    {
        // `explorer.exe` returns exit code 1 even on success, so spawning without checking status avoids false errors.
        Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .spawn()
            .map(|_| ())
            .map_err(|err| CoreError::Platform(format!("launch explorer: {err}")))
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = path;
        Err(CoreError::Platform(
            "reveal in file manager is unsupported on this platform".to_owned(),
        ))
    }
}

/// Launches macOS Quick Look preview (`qlmanage -p`) without blocking the caller.
pub fn preview_quick_look(path: &Path) -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        if !path.exists() {
            return Err(CoreError::NotFound(path.display().to_string()));
        }
        let mut cmd = Command::new("qlmanage");
        cmd.arg("-p").arg(path);
        spawn_detached(&mut cmd, "spawn qlmanage", path)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Err(CoreError::Platform(
            "Quick Look preview is only supported on macOS".to_owned(),
        ))
    }
}

/// Opens a native folder selection dialog, returning `Ok(None)` when canceled by the user.
pub fn pick_folder_dialog() -> Result<Option<PathBuf>, CoreError> {
    #[cfg(target_os = "macos")]
    {
        let output = run_osascript("POSIX path of (choose folder)")?;
        if output.status.success() {
            let selected = String::from_utf8_lossy(&output.stdout);
            let trimmed = selected.trim_end_matches(['\r', '\n']);
            return Ok((!trimmed.is_empty()).then(|| PathBuf::from(trimmed)));
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        if stderr.contains("-128") || stderr.to_ascii_lowercase().contains("user canceled") {
            return Ok(None);
        }

        Err(CoreError::Platform(format!(
            "folder dialog failed: {}",
            stderr.trim()
        )))
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(CoreError::Platform(
            "folder picker dialog is not implemented on this platform".to_owned(),
        ))
    }
}

/// Opens macOS System Settings directly to the Full Disk Access privacy pane.
pub fn open_full_disk_access_settings() -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        let url = "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles";
        let status = Command::new("open")
            .arg(url)
            .status()
            .map_err(|err| CoreError::Platform(format!("open system settings: {err}")))?;
        if status.success() {
            Ok(())
        } else {
            Err(CoreError::Platform(format!(
                "open system settings exited with status {status}"
            )))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(CoreError::Platform(
            "Full Disk Access settings are only available on macOS".to_owned(),
        ))
    }
}

pub(crate) fn resolve_terminal_dir(path: &Path) -> Result<&Path, CoreError> {
    if !path.exists() {
        return Err(CoreError::NotFound(path.display().to_string()));
    }
    if path.is_file() {
        Ok(path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new(".")))
    } else {
        Ok(path)
    }
}

#[cfg(target_os = "macos")]
fn run_osascript(script: &str) -> Result<std::process::Output, CoreError> {
    Command::new("osascript")
        .args(["-e", script])
        .stdin(Stdio::null())
        .output()
        .map_err(|err| CoreError::Platform(format!("launch osascript: {err}")))
}

#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn spawn_detached(cmd: &mut Command, label: &str, target: &Path) -> Result<(), CoreError> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|err| CoreError::Platform(format!("{label} for {}: {err}", target.display())))?;

    // Reap the child on a detached thread so repeated launches never leave zombie processes.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn run_status(program: &str, args: &[&str], target: &Path) -> Result<(), CoreError> {
    let status = Command::new(program)
        .args(args)
        .arg(target)
        .status()
        .map_err(|err| CoreError::Platform(format!("launch {program}: {err}")))?;
    if status.success() {
        Ok(())
    } else {
        Err(CoreError::Platform(format!(
            "{program} for {} exited with status {status}",
            target.display()
        )))
    }
}
