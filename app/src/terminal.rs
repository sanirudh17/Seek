//! "Open in Terminal" in the folder on screen: one click from the folder to a
//! shell there. Windows Terminal when it is installed, else PowerShell. It
//! runs as the person, in its own window; Seek only starts it.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Terminal,
}

/// A program on PATH (with PATHEXT's extensions), as `where` finds it.
fn on_path(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let exts = ["exe", "cmd", "bat", "ps1"];
    std::env::split_paths(&path).find_map(|dir| {
        exts.iter().map(|e| dir.join(format!("{name}.{e}"))).find(|p| p.is_file())
    })
}

/// Windows Terminal's launcher: its App Execution Alias, or on PATH.
fn windows_terminal() -> Option<PathBuf> {
    static WT: OnceLock<Option<PathBuf>> = OnceLock::new();
    WT.get_or_init(|| {
        on_path("wt").or_else(|| {
            let alias = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\wt.exe");
            // An alias is a reparse point: exists() follows it, so check the entry itself.
            std::fs::symlink_metadata(&alias).ok().map(|_| alias)
        })
    })
    .clone()
}

fn powershell() -> PathBuf {
    on_path("pwsh").unwrap_or_else(|| {
        let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
    })
}

/// The program and arguments that start `tool` in `folder`.
pub(crate) fn plan(_tool: Tool, folder: &Path, wt: Option<&Path>, shell: &Path) -> (PathBuf, Vec<String>) {
    let folder = folder.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    match wt {
        // `-d` opens the new tab in the folder.
        Some(wt) => (wt.to_path_buf(), vec!["-d".into(), folder]),
        None => (shell.to_path_buf(), vec!["-NoExit".into()]),
    }
}

/// Starts `tool` in `folder`, in a window of its own.
pub fn open(tool: Tool, folder: PathBuf) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if !folder.is_dir() {
        return Err("That folder no longer exists.".into());
    }
    let (program, args) = plan(tool, &folder, windows_terminal().as_deref(), &powershell());
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    std::process::Command::new(&program)
        .args(&args)
        .current_dir(&folder)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Couldn't start {}: {e}", program.file_name().unwrap_or_default().to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_terminal_starts_in_the_folder() {
        let folder = Path::new(r"C:\Projects\my site");
        let wt = Path::new(r"C:\wt.exe");
        let ps = Path::new(r"C:\ps.exe");
        assert_eq!(plan(Tool::Terminal, folder, Some(wt), ps).1, ["-d", r"C:\Projects\my site"]);
        assert_eq!(plan(Tool::Terminal, folder, None, ps), (ps.to_path_buf(), vec!["-NoExit".to_string()]));
        assert_eq!(plan(Tool::Terminal, Path::new(r"\\?\C:\x"), Some(wt), ps).1[1], r"C:\x");
    }
}
