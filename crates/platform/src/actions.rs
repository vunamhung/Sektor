//! OS shell and desktop actions (trash, reveal, Quick Look, dialogs, system settings).

use std::path::{Path, PathBuf};
use std::process::Command;

use sektor_core::CoreError;

/// Moves `path` to the OS trash / recycle bin.
pub fn move_to_trash(path: &Path) -> Result<(), CoreError> {
    trash::delete(path)
        .map_err(|err| CoreError::Platform(format!("move to trash {}: {err}", path.display())))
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
        use std::process::Stdio;

        if !path.exists() {
            return Err(CoreError::NotFound(path.display().to_string()));
        }

        let mut child = Command::new("qlmanage")
            .arg("-p")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|err| {
                CoreError::Platform(format!("spawn qlmanage for {}: {err}", path.display()))
            })?;

        // Reap the preview child on a detached thread so repeated previews never leave zombies.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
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
        use std::process::Stdio;

        let output = Command::new("osascript")
            .args(["-e", "POSIX path of (choose folder)"])
            .stdin(Stdio::null())
            .output()
            .map_err(|err| CoreError::Platform(format!("launch osascript: {err}")))?;

        if output.status.success() {
            let selected = String::from_utf8_lossy(&output.stdout);
            let trimmed = selected.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                return Ok(None);
            }
            return Ok(Some(PathBuf::from(trimmed)));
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
