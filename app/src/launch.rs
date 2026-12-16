//! Opening files the way Explorer's double-click does.
//!
//! A bare `ShellExecuteW` from the search worker failed downloaded installers:
//! that thread has no COM apartment and no message loop, the call passed no
//! owner window and no working directory, and the whole worker waited while
//! Windows hashed a large unsigned file for its download security check. The
//! "Open File – Security Warning" and SmartScreen prompts then either never
//! appeared or opened behind Seek, so the setup seemed to do nothing.
//!
//! Each open now runs on its own short-lived STA thread with COM initialised,
//! the main window as owner (so prompts come to the front), the file's folder
//! as working directory (installers that read files beside themselves need
//! it), the default verb and `SEE_MASK_NOASYNC` so the thread outlives the
//! Shell's own work. The Windows security checks still run.
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicIsize, Ordering},
};

static OWNER: AtomicIsize = AtomicIsize::new(0);

/// Remember the main window so launch prompts have an owner.
pub fn set_owner(window: &gpui::Window) {
    if let Some(hwnd) = crate::instance::hwnd(window) {
        OWNER.store(hwnd as isize, Ordering::Relaxed);
    }
}

/// The main window, for Windows' own dialogs and menus; 0 before it exists.
pub fn owner() -> isize {
    OWNER.load(Ordering::Relaxed)
}

/// What the Shell is asked to run: `(file, parameters, working folder)`.
pub(crate) fn plan(path: &Path, reveal: bool) -> (PathBuf, Option<String>, Option<PathBuf>) {
    if reveal {
        (
            PathBuf::from("explorer.exe"),
            Some(format!("/select,\"{}\"", path.display())),
            None,
        )
    } else {
        (
            path.to_path_buf(),
            None,
            path.parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(Path::to_path_buf),
        )
    }
}

/// Opens or reveals `path` on its own thread; `done` receives the outcome.
/// A cancelled security prompt (error 1223) counts as success: the person chose it.
pub fn open(path: PathBuf, reveal: bool, done: impl FnOnce(Result<(), String>) + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("seek-launch".into())
        .spawn(move || done(shell_execute(&path, reveal)));
    if let Err(error) = spawned {
        eprintln!("cannot start launch thread: {error}");
    }
}

fn shell_execute(path: &Path, reveal: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
        UI::{
            Shell::{
                SEE_MASK_FLAG_LOG_USAGE, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW,
                ShellExecuteExW,
            },
            WindowsAndMessaging::{AllowSetForegroundWindow, SW_SHOWNORMAL},
        },
    };
    let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<u16>>();
    let (file, parameters, directory) = plan(path, reveal);
    let file = wide(file.as_os_str());
    let parameters = parameters.map(|p| wide(std::ffi::OsStr::new(&p)));
    let directory = directory.map(|d| wide(d.as_os_str()));
    let initialised = unsafe {
        CoInitializeEx(
            std::ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    } >= 0;
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of_val(&info) as u32;
    // INVOKEIDLIST resolves the verb through the item's context menu, as
    // Explorer does (DelegateExecute and other COM-only handlers).
    info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_LOG_USAGE | SEE_MASK_INVOKEIDLIST;
    info.hwnd = OWNER.load(Ordering::Relaxed) as _;
    // Null verb: the association's default action, as a double-click in Explorer.
    info.lpVerb = std::ptr::null();
    info.lpFile = file.as_ptr();
    info.lpParameters = parameters.as_ref().map_or(std::ptr::null(), |p| p.as_ptr());
    info.lpDirectory = directory.as_ref().map_or(std::ptr::null(), |d| d.as_ptr());
    info.nShow = SW_SHOWNORMAL;
    // The launched app may bring its window forward over Seek.
    unsafe { AllowSetForegroundWindow(u32::MAX) };
    let ok = unsafe { ShellExecuteExW(&mut info) } != 0;
    let error = std::io::Error::last_os_error();
    if initialised {
        unsafe { CoUninitialize() };
    }
    if ok || error.raw_os_error() == Some(1223) {
        Ok(())
    } else {
        Err(format!("Windows could not open the file: {error}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opening_runs_in_the_files_folder_and_reveal_selects_it() {
        let path = Path::new(r"C:\Users\me\Downloads\setup.exe");
        let (file, parameters, directory) = plan(path, false);
        assert_eq!(file, path);
        assert_eq!(parameters, None);
        assert_eq!(directory.as_deref(), Some(Path::new(r"C:\Users\me\Downloads")));
        let (file, parameters, directory) = plan(path, true);
        assert_eq!(file, Path::new("explorer.exe"));
        assert_eq!(
            parameters.as_deref(),
            Some(r#"/select,"C:\Users\me\Downloads\setup.exe""#)
        );
        assert_eq!(directory, None);
    }
}
