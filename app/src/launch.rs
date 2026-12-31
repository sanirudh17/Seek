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

/// Files being opened now: a second open of one waits for the first to finish.
static OPENING: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Marks `path` as being opened; false when it already is (a repeated Enter or double-click).
pub fn begin(path: &Path) -> bool {
    let mut opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if opening.iter().any(|p| p == path) {
        return false;
    }
    opening.push(path.to_path_buf());
    true
}

/// The open of `path` is done (started, refused or cancelled).
pub fn end(path: &Path) {
    OPENING.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p != path);
}

/// The program being started now and when Seek handed it over, until its
/// window shows: the status bar says Windows is checking it, since a large
/// new download can be held for seconds by the malware scan.
static STARTING: std::sync::Mutex<Option<(PathBuf, std::time::Instant)>> = std::sync::Mutex::new(None);

fn set_starting(path: Option<&Path>) {
    *STARTING.lock().unwrap_or_else(|e| e.into_inner()) = path.map(|p| (p.to_path_buf(), std::time::Instant::now()));
}

/// `path` has shown (or given up): the note goes, unless another program is starting.
fn done_starting(path: &Path) {
    let mut starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    if starting.as_ref().is_some_and(|(p, _)| p == path) {
        *starting = None;
    }
}

/// Whether a program handed over is still on its way.
pub fn starting() -> bool {
    STARTING.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The status bar's note while a program takes more than a second to show.
pub fn starting_note() -> Option<String> {
    let starting = STARTING.lock().unwrap_or_else(|e| e.into_inner());
    let (path, since) = starting.as_ref()?;
    (since.elapsed() >= std::time::Duration::from_secs(1)).then(|| {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        format!("Windows is checking {name}…")
    })
}

/// Programs already checked ahead this session.
static WARMED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<PathBuf>>> =
    std::sync::LazyLock::new(Default::default);

/// Opens programs a folder shows, without running them, one at a time in the
/// background, as Explorer does when it reads their icons and details. WHY:
/// Windows scans a program it has not seen on its first open, of any kind,
/// and whoever opens it first waits: measured on a new 453 MB installer,
/// 14.9 s when that first open was Enter's, 0 ms when the folder had been
/// shown 20 s earlier. Reading ahead moves the wait off the click.
pub fn warm<'a>(paths: impl IntoIterator<Item = &'a Path>) {
    let fresh: Vec<PathBuf> = {
        let mut warmed = WARMED.lock().unwrap_or_else(|e| e.into_inner());
        let fresh: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| is_program(p) && !warmed.contains(*p))
            .take(24)
            .map(Path::to_path_buf)
            .collect();
        warmed.extend(fresh.iter().cloned());
        fresh
    };
    if fresh.is_empty() {
        return;
    }
    let _ = std::thread::Builder::new().name("seek-warm".into()).spawn(move || {
        use std::os::windows::fs::OpenOptionsExt;
        for path in fresh {
            // Shared with everyone, so a browser still writing it or Seek's
            // own launch is never in the way; dropped at once.
            let begun = std::time::Instant::now();
            let opened = std::fs::OpenOptions::new().read(true).share_mode(7).open(&path);
            let waited = begun.elapsed().as_millis();
            if waited > 200 {
                trace(&format!("warm: {} checked in {waited} ms ({})", path.display(), opened.is_ok()));
            }
        }
    });
}

static LOG: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

/// Opening files is logged with the time of each step, so a slow open can be
/// traced afterwards: to `launch.log` in Seek's data folder (kept under
/// 64 KB), or to the file SEEK_LAUNCH_TRACE names.
pub fn set_log(folder: &Path) {
    let _ = LOG.set(folder.join("launch.log"));
}

pub fn trace(step: &str) {
    use std::io::Write;
    let file = std::env::var_os("SEEK_LAUNCH_TRACE")
        .map(PathBuf::from)
        .or_else(|| LOG.get().cloned());
    let Some(file) = file else { return };
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 64 * 1024) {
        let _ = std::fs::remove_file(&file);
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    if let Ok(mut out) = std::fs::OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(out, "{now} {step}");
    }
}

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
    // A program or installer is opened by the Explorer already running, as
    // its own double-click does. Asked from Seek's launch thread, Windows
    // started SmartScreen's check of a downloaded program and waited on a
    // prompt that never appeared; starting explorer.exe for it instead
    // took about ten seconds, a new Explorer warming up its own check.
    trace(&format!("shell_execute {}", path.display()));
    if reveal {
        crate::reveals::own_request();
    }
    if !reveal && is_program(path) {
        set_starting(Some(path));
        let result = through_explorer(path);
        trace(&format!("through_explorer returned {result:?}"));
        if result.is_ok() {
            watch_start(path);
            return Ok(());
        }
        done_starting(path);
        // Not through Seek's own ShellExecute: there SmartScreen's check
        // of a downloaded program waits on a prompt it never shows. A new
        // Explorer is slower to start, but its prompts appear.
        let started = std::process::Command::new("explorer.exe").arg(path).spawn();
        trace(&format!("explorer.exe started: {}", started.is_ok()));
        if started.is_ok() {
            return Ok(());
        }
    }
    let result = shell_execute_here(path, reveal);
    trace(&format!("shell_execute_here returned {result:?}"));
    result
}

/// Logs when the program handed to Explorer starts, when its first window
/// shows and how much processor time it had used by then, for up to a
/// minute. A long wait with little time used is Windows holding the program
/// back (a malware scan, say); a long wait with much time used is the
/// program's own start.
fn watch_start(path: &Path) {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, FILETIME, HWND, LPARAM},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Threading::{
                GetExitCodeProcess, GetProcessTimes, OpenProcess,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId, IsWindowVisible},
    };
    const STILL_ACTIVE: u32 = 259;
    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }
    // The newest process started from `path` since `since` (FILETIME ticks).
    unsafe fn find(path: &Path, since: u64) -> Option<(u32, *mut core::ffi::c_void)> {
        let name: Vec<u16> = path.file_name()?.to_string_lossy().to_lowercase().encode_utf16().collect();
        let wanted = path.to_string_lossy().to_lowercase();
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snapshot.is_null() || snapshot as isize == -1 {
            return None;
        }
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        let mut more = unsafe { Process32FirstW(snapshot, &mut entry) } != 0;
        while more && found.is_none() {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            let exe = String::from_utf16_lossy(&entry.szExeFile[..len]).to_lowercase();
            if exe.encode_utf16().eq(name.iter().copied()) {
                let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID) };
                if !process.is_null() {
                    let mut buffer = [0u16; 1024];
                    let mut size = buffer.len() as u32;
                    let same = unsafe { QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size) } != 0
                        && String::from_utf16_lossy(&buffer[..size as usize]).to_lowercase() == wanted;
                    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
                    let (mut created, mut a, mut b, mut c) = (zero, zero, zero, zero);
                    let fresh = unsafe { GetProcessTimes(process, &mut created, &mut a, &mut b, &mut c) } != 0
                        && ticks(created) >= since;
                    if same && fresh {
                        found = Some((entry.th32ProcessID, process));
                    } else {
                        unsafe { CloseHandle(process) };
                    }
                }
            }
            more = unsafe { Process32NextW(snapshot, &mut entry) } != 0;
        }
        unsafe { CloseHandle(snapshot) };
        found
    }
    unsafe extern "system" fn shown(window: HWND, data: LPARAM) -> i32 {
        let (pid, seen) = unsafe { &mut *(data as *mut (u32, bool)) };
        let mut owner = 0;
        unsafe { GetWindowThreadProcessId(window, &mut owner) };
        if owner == *pid && unsafe { IsWindowVisible(window) } != 0 {
            *seen = true;
            return 0;
        }
        1
    }
    let path = path.to_path_buf();
    let since = {
        // Now, less a second, in FILETIME ticks (100 ns since 1601).
        let unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64 / 100)
            .unwrap_or_default();
        (unix + 116_444_736_000_000_000).saturating_sub(10_000_000)
    };
    let _ = std::thread::Builder::new().name("seek-launch-watch".into()).spawn(move || {
        let begun = std::time::Instant::now();
        let limit = std::time::Duration::from_secs(60);
        // 200 ms keeps status updates responsive without taking 40 full process
        // snapshots per second while waiting on UAC or SmartScreen prompts.
        let tick = std::time::Duration::from_millis(200);
        let (pid, process) = loop {
            if let Some(found) = unsafe { find(&path, since) } {
                break found;
            }
            if begun.elapsed() > limit {
                trace("watch: no process started within a minute");
                done_starting(&path);
                return;
            }
            std::thread::sleep(tick);
        };
        trace(&format!("watch: process {pid} seen after {} ms", begun.elapsed().as_millis()));
        loop {
            let mut data = (pid, false);
            unsafe { EnumWindows(Some(shown), &mut data as *mut _ as LPARAM) };
            let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            let (mut a, mut b, mut kernel, mut user) = (zero, zero, zero, zero);
            unsafe { GetProcessTimes(process, &mut a, &mut b, &mut kernel, &mut user) };
            let busy = (ticks(kernel) + ticks(user)) / 10_000;
            let mut code = 0;
            let ended = unsafe { GetExitCodeProcess(process, &mut code) } != 0 && code != STILL_ACTIVE;
            let waited = begun.elapsed().as_millis();
            if data.1 {
                trace(&format!("watch: window shown after {waited} ms, program used {busy} ms of processor"));
                break;
            }
            if ended {
                trace(&format!("watch: program ended after {waited} ms without a window (exit {code}), used {busy} ms"));
                break;
            }
            if begun.elapsed() > limit {
                trace(&format!("watch: no window within a minute, program used {busy} ms"));
                break;
            }
            std::thread::sleep(tick);
        }
        unsafe { CloseHandle(process) };
        done_starting(&path);
    });
}

/// Asks the running Explorer (the desktop's shell view) to open `path`,
/// inside its own process: the same path a double-click on the desktop or
/// in a folder window takes. Its prompts appear at once, in front.
fn through_explorer(path: &Path) -> windows::core::Result<()> {
    use windows::{
        core::BSTR,
        Win32::System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Variant::VARIANT,
        },
    };
    let folder = path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    unsafe {
        let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| {
            let shell = explorer_shell()?;
            // Explorer may bring the program's window forward over Seek.
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
            shell.ShellExecute(
                &BSTR::from(path.to_string_lossy().as_ref()),
                &VARIANT::from(""),
                &VARIANT::from(folder.as_str()),
                &VARIANT::from(""),
                &VARIANT::from(1i32),
            )
        })();
        if initialised {
            CoUninitialize();
        }
        result
    }
}

/// The running Explorer's Shell object, reached through the desktop's view.
fn explorer_shell() -> windows::core::Result<windows::Win32::UI::Shell::IShellDispatch2> {
    use windows::{
        core::Interface,
        Win32::{
            System::{
                Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, IDispatch, IServiceProvider},
                Variant::VARIANT,
            },
            UI::Shell::{
                IShellBrowser, IShellFolderViewDual, IShellWindows, SID_STopLevelBrowser, SVGIO_BACKGROUND,
                SWC_DESKTOP, SWFO_NEEDDISPATCH, ShellWindows,
            },
        },
    };
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let none = VARIANT::default();
        let mut hwnd = 0i32;
        let desktop = windows.FindWindowSW(&none, &none, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
        let provider: IServiceProvider = desktop.cast()?;
        let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
        let view = browser.QueryActiveShellView()?;
        let background: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
        let folder_view: IShellFolderViewDual = background.cast()?;
        folder_view.Application()?.cast()
    }
}

fn shell_execute_here(path: &Path, reveal: bool) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize},
        UI::{
            Shell::{
                SEE_MASK_FLAG_LOG_USAGE, SEE_MASK_INVOKEIDLIST, SEE_MASK_NOASYNC,
                SHELLEXECUTEINFOW,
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
    // Windows' own prompts stay on: a program or installer just downloaded
    // must get its "Do you want to run this file?" check, or it won't start.
    info.fMask = SEE_MASK_NOASYNC | SEE_MASK_FLAG_LOG_USAGE | SEE_MASK_INVOKEIDLIST;
    info.hwnd = OWNER.load(Ordering::Relaxed) as _;
    // Null verb: the association's default action, as a double-click in
    // Explorer. A file no installed app opens gets Windows' "Open with"
    // list instead of its "Application not found" box.
    let open_with = wide(std::ffi::OsStr::new("openas"));
    info.lpVerb = if !reveal && path.is_file() && !has_open_command(path) {
        open_with.as_ptr()
    } else {
        std::ptr::null()
    };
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

/// Programs and installers: the files SmartScreen checks before they run.
fn is_program(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
        [
            "exe", "msi", "msp", "msix", "msixbundle", "appx", "appxbundle", "bat", "cmd", "com", "scr",
        ]
        .iter()
        .any(|p| ext.eq_ignore_ascii_case(p))
    })
}

/// Whether Windows has a program to open this kind of file with. Programs,
/// installers and shortcuts always do.
fn has_open_command(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_NOTRUNCATE, ASSOCSTR_COMMAND, AssocQueryStringW};
    let Some(ext) = path.extension() else {
        return false;
    };
    let mut assoc: Vec<u16> = std::ffi::OsStr::new(".").encode_wide().chain(ext.encode_wide()).chain(Some(0)).collect();
    let mut size = 0u32;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE,
            ASSOCSTR_COMMAND,
            assoc.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null_mut(),
            &mut size,
        )
    };
    // S_FALSE (1) with the length asked for: there is a command.
    if hr < 0 || size <= 1 {
        return false;
    }
    // A command whose program was uninstalled is no command: Windows would
    // only say "Application not found".
    use windows_sys::Win32::UI::Shell::ASSOCSTR_EXECUTABLE;
    let mut buffer = vec![0u16; 1024];
    let mut len = buffer.len() as u32;
    let hr = unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN | ASSOCF_NOTRUNCATE,
            ASSOCSTR_EXECUTABLE,
            assoc.as_mut_ptr(),
            std::ptr::null(),
            buffer.as_mut_ptr(),
            &mut len,
        )
    };
    if hr != 0 {
        return true; // A COM or packaged handler, with no program file to check.
    }
    let program = String::from_utf16_lossy(&buffer[..len.saturating_sub(1) as usize]);
    let program = Path::new(program.trim_matches('"'));
    !program.is_absolute() || program.exists()
}

#[cfg(test)]
mod tests {
    /// Reaches the running Explorer's Shell object without opening anything.
    #[test]
    #[ignore = "needs a signed-in desktop with Explorer running"]
    fn the_running_explorer_can_be_asked() {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let t = std::time::Instant::now();
        super::explorer_shell().unwrap();
        eprintln!("Explorer's Shell object in {:?}", t.elapsed());
    }
    #[test]
    fn programs_have_an_open_command_and_unknown_kinds_do_not() {
        use std::path::Path;
        assert!(super::has_open_command(Path::new(r"C:\x\setup.exe")));
        assert!(super::has_open_command(Path::new(r"C:\x\setup.msi")));
        assert!(super::has_open_command(Path::new(r"C:\x\notes.txt")));
        assert!(!super::has_open_command(Path::new(r"C:\x\notes.seekunknown7391")));
        assert!(!super::has_open_command(Path::new(r"C:\x\README")));
    }
    use super::*;
    #[test]
    fn opening_runs_in_the_files_folder_and_reveal_selects_it() {
        let path = Path::new(r"C:\Users\me\Downloads\notes.txt");
        let (file, parameters, directory) = plan(path, false);
        assert_eq!(file, path);
        assert_eq!(parameters, None);
        assert_eq!(directory.as_deref(), Some(Path::new(r"C:\Users\me\Downloads")));
        // Programs and installers are opened by the running Explorer.
        assert!(super::is_program(Path::new(r"C:\Users\me\Downloads\setup.exe")));
        assert!(super::is_program(Path::new(r"C:\Users\me\Downloads\Tool.MSI")));
        assert!(!super::is_program(path));
        let path = Path::new(r"C:\Users\me\Downloads\setup.exe");
        let (file, parameters, directory) = plan(path, true);
        assert_eq!(file, Path::new("explorer.exe"));
        assert_eq!(
            parameters.as_deref(),
            Some(r#"/select,"C:\Users\me\Downloads\setup.exe""#)
        );
        assert_eq!(directory, None);
    }
}
