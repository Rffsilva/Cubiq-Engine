//! Small differences between the Mac (the main platform), Windows and
//! Linux: where the home folder is, where games keep their data, and the
//! console window a packaged Windows game should not show.

use std::path::PathBuf;

/// The user's home folder: `HOME` on macOS and Linux, `USERPROFILE` on
/// Windows (where `HOME` is usually unset, but honoured when a shell such
/// as Git Bash sets it).
pub fn home_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        var("USERPROFILE").or_else(|| var("HOME"))
    } else {
        var("HOME")
    }
}

/// The folder for per-user app data: `~/Library/Application Support` on
/// macOS, `%APPDATA%` (Roaming) on Windows, `$XDG_DATA_HOME` or
/// `~/.local/share` elsewhere.
pub fn data_base_dir() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        Some(home_dir()?.join("Library").join("Application Support"))
    } else if cfg!(windows) {
        var("APPDATA").or_else(|| Some(home_dir()?.join("AppData").join("Roaming")))
    } else {
        var("XDG_DATA_HOME").or_else(|| Some(home_dir()?.join(".local").join("share")))
    }
}

/// The engine is one console program, so Windows opens a console window
/// beside a packaged game that was double-clicked. Close it when nothing
/// else shares it (started from Explorer); keep it when the game was
/// started from a terminal, so its messages still show there.
pub fn hide_own_console() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};
        let mut ids = [0u32; 2];
        // SAFETY: the buffer is valid for 2 ids; both calls take no other pointers.
        unsafe {
            if GetConsoleProcessList(ids.as_mut_ptr(), ids.len() as u32) == 1 {
                FreeConsole();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_exist_somewhere() {
        // CI machines have a home folder on every platform.
        assert!(home_dir().is_some());
        let base = data_base_dir().unwrap();
        if cfg!(target_os = "macos") {
            assert!(base.ends_with("Library/Application Support"));
        }
    }
}
