//! "Show in folder" from other apps, while Seek is the default file manager.
//!
//! WHY: a folder another app *opens* follows the default verb and comes to
//! Seek (explorer_menu.rs), but "show this file in its folder" can start File
//! Explorer itself (explorer.exe /select), which asks no one. So while Seek runs it notices a File Explorer window that
//! has just appeared with something already selected in it, shows that item in
//! Seek and closes the window. A window a person opens themselves has nothing
//! selected and is left alone, as are windows that were already open, windows
//! with several tabs, and the one Seek's own "Show in Explorer" asked for.
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        System::{
            Com::{CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
            Variant::VARIANT,
        },
        UI::Shell::{FolderItem, IShellFolderViewDual, IShellWindows, IWebBrowser2, ShellWindows},
    },
    core::Interface,
};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Input::KeyboardAndMouse::{GetAsyncKeyState, INPUT, INPUT_MOUSE, SendInput, VK_LBUTTON},
        WindowsAndMessaging::*,
    },
};

/// How long a new window has to show a selection. Explorer selects the item
/// once its list is filled.
const WAIT: Duration = Duration::from_millis(2500);

/// When Seek last asked for File Explorer itself (milliseconds since 1970).
static OWN: AtomicU64 = AtomicU64::new(0);

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Seek's own "Show in Explorer": the window it opens stays.
pub fn own_request() {
    OWN.store(now(), Ordering::Relaxed);
}

/// Whether `hwnd` is a File Explorer folder window.
fn is_explorer(hwnd: HWND) -> bool {
    let mut name = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32) };
    String::from_utf16_lossy(&name[..n.max(0) as usize]) == "CabinetWClass"
}

unsafe extern "system" fn collect(hwnd: HWND, seen: isize) -> i32 {
    if is_explorer(hwnd) {
        unsafe { (*(seen as *mut HashSet<isize>)).insert(hwnd as isize) };
    }
    1
}

unsafe extern "system" fn came_forward(_: HWINEVENTHOOK, _: u32, hwnd: HWND, _: i32, _: i32, _: u32, _: u32) {
    // Runs inside this thread's GetMessage: leave the work for its loop.
    unsafe { PostThreadMessageW(windows_sys::Win32::System::Threading::GetCurrentThreadId(), WM_APP, hwnd as usize, 0) };
}

/// Watches until Seek exits. `wanted` is asked for each new window; `show`
/// receives the item to show and must bring Seek forward.
pub fn watch(
    wanted: impl Fn() -> bool + Send + 'static,
    show: impl Fn(PathBuf) + Send + 'static,
) -> std::io::Result<()> {
    std::thread::Builder::new()
        .name("seek-reveals".into())
        .spawn(move || unsafe {
            let initialised = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let mut seen = HashSet::<isize>::new();
            EnumWindows(Some(collect), &raw mut seen as isize);
            // Only a window coming to the front wakes this thread.
            let hook = SetWinEventHook(
                EVENT_SYSTEM_FOREGROUND,
                EVENT_SYSTEM_FOREGROUND,
                std::ptr::null_mut(),
                Some(came_forward),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                if message.message != WM_APP || !message.hwnd.is_null() {
                    DispatchMessageW(&message);
                    continue;
                }
                let hwnd = message.wParam as HWND;
                if !is_explorer(hwnd) {
                    continue;
                }
                // Closed windows' handles are used again by new ones.
                seen.retain(|h| IsWindow(*h as HWND) != 0);
                if !seen.insert(hwnd as isize) || !wanted() {
                    continue;
                }
                if now().saturating_sub(OWN.swap(0, Ordering::Relaxed)) < 10_000 {
                    continue;
                }
                if let Some((item, browser)) = selected_soon(hwnd) {
                    let _ = show_and_close(item, &browser, &show);
                }
            }
            UnhookWinEvent(hook);
            if initialised {
                CoUninitialize();
            }
        })
        .map(|_| ())
}

fn show_and_close(item: PathBuf, browser: &IWebBrowser2, show: &impl Fn(PathBuf)) -> windows::core::Result<()> {
    // Windows lets a program come forward right after it received input; an
    // empty mouse event counts and moves nothing.
    let empty = INPUT { r#type: INPUT_MOUSE, ..Default::default() };
    unsafe { SendInput(1, &empty, std::mem::size_of::<INPUT>() as i32) };
    show(item);
    // Seek comes forward first, so closing this doesn't raise another app.
    std::thread::sleep(Duration::from_millis(90));
    unsafe { browser.Quit() }
}

/// What is selected in the new window, once it is; `None` if nothing is in
/// time, or a click in the meantime means a person is using the window.
fn selected_soon(hwnd: HWND) -> Option<(PathBuf, IWebBrowser2)> {
    let clicked = || unsafe { GetAsyncKeyState(VK_LBUTTON as i32) } != 0;
    clicked();
    let started = Instant::now();
    let mut found = None;
    while found.is_none() && started.elapsed() < WAIT {
        std::thread::sleep(Duration::from_millis(30));
        if clicked() || unsafe { IsWindow(hwnd) } == 0 {
            return None;
        }
        found = selected(hwnd).ok().flatten();
    }
    found
}

fn selected(hwnd: HWND) -> windows::core::Result<Option<(PathBuf, IWebBrowser2)>> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
        let mut tabs = vec![];
        for i in 0..windows.Count()? {
            let Ok(browser) = windows.Item(&VARIANT::from(i)).and_then(|item| item.cast::<IWebBrowser2>()) else {
                continue;
            };
            if browser.HWND().is_ok_and(|h| h.0 as isize == hwnd as isize) {
                tabs.push(browser);
            }
        }
        // Several tabs: a session of the person's own, not a single reveal.
        let [browser] = tabs.as_slice() else { return Ok(None) };
        let view: IShellFolderViewDual = browser.Document()?.cast()?;
        let items = view.SelectedItems()?;
        if items.Count()? == 0 {
            return Ok(None);
        }
        let item: FolderItem = items.Item(&VARIANT::from(0i32))?;
        let path = PathBuf::from(item.Path()?.to_string());
        Ok(shown_by_seek(&path).then(|| (path, browser.clone())))
    }
}

/// Real files and folders only: Control Panel, This PC and the Recycle Bin
/// stay in File Explorer.
fn shown_by_seek(path: &Path) -> bool {
    path.is_absolute() && path.exists()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_that_are_not_files_stay_in_explorer() {
        let real = tempfile::tempdir().unwrap();
        assert!(shown_by_seek(real.path()));
        assert!(!shown_by_seek(&real.path().join("gone.txt")));
        assert!(!shown_by_seek(Path::new("::{645FF040-5081-101B-9F08-00AA002F954E}")));
        assert!(!shown_by_seek(Path::new("")));
    }

    /// A real File Explorer window opened on a file, as other apps ask for it.
    /// Windows show for about a second each, so it is run by hand:
    /// `cargo test -p seek another_apps_reveal -- --ignored`.
    /// (Not through SHOpenFolderAndSelectItems: with Seek as the default that
    /// call may open the folder in the person's own Seek.)
    #[test]
    #[ignore = "opens File Explorer windows"]
    fn another_apps_reveal_comes_to_seek_and_a_plain_window_does_not() {
        use std::os::windows::process::CommandExt;
        let real = tempfile::tempdir().unwrap();
        let file = real.path().join("Shown by another app.txt");
        std::fs::write(&file, "x").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        watch(|| true, move |path| tx.send(path).unwrap()).unwrap();
        std::thread::sleep(Duration::from_millis(400));
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).unwrap();
            let asked = Instant::now();
            std::process::Command::new("explorer.exe").raw_arg(format!("/select,\"{}\"", file.display())).spawn().unwrap();
            let got = rx.recv_timeout(Duration::from_secs(10)).expect("the reveal reached Seek");
            println!("reached Seek after {} ms", asked.elapsed().as_millis());
            assert_eq!(got.file_name(), file.file_name());
            std::thread::sleep(Duration::from_millis(900));
            assert!(window_of(real.path()).is_none(), "File Explorer's window closed");
            // A folder opened plainly stays.
            std::process::Command::new("explorer.exe").arg(real.path()).spawn().unwrap();
            assert!(rx.recv_timeout(Duration::from_secs(5)).is_err());
            let plain = window_of(real.path()).expect("a plain window is left alone");
            plain.Quit().unwrap();
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    unsafe fn window_of(folder: &Path) -> Option<IWebBrowser2> {
        let name = folder.file_name()?.to_string_lossy().into_owned();
        unsafe {
            let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER).ok()?;
            (0..windows.Count().ok()?)
                .filter_map(|i| windows.Item(&VARIANT::from(i)).ok()?.cast::<IWebBrowser2>().ok())
                .find(|b| b.LocationURL().is_ok_and(|url| url.to_string().contains(&name)))
        }
    }
}
