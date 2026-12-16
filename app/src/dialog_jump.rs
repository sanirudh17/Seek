//! Ctrl+G in another app's Open or Save dialog jumps it to the folder open in
//! Seek.
//!
//! Those dialogs are drawn by Windows inside each app, so no file manager can
//! replace them. Instead, while one is in front, Seek holds Ctrl+G (and only
//! then, so the key is never taken from other windows). Pressing it types the
//! folder into the dialog's file name box and presses Open, which is how the
//! dialog itself navigates; the name that was in the box is put back.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook},
        Input::KeyboardAndMouse::{MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey},
        WindowsAndMessaging::*,
    },
};

/// The folder open in Seek's active pane, if any.
static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
const HOTKEY: i32 = 0x5eec;
const VK_G: u32 = b'G' as u32;
/// Control id of the Open button in every common file dialog.
const IDOK_BUTTON: usize = 1;

/// Records the folder open in Seek; called as the window draws, so cheap when
/// nothing changed.
pub fn set_folder(folder: Option<&Path>) {
    let mut current = FOLDER.lock().unwrap();
    if current.as_deref() != folder {
        *current = folder.map(Path::to_path_buf);
    }
}

/// Starts watching for file dialogs, once per process.
pub fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new()
            .name("seek-dialog-jump".into())
            .spawn(|| unsafe { run() });
    });
}

thread_local! {
    static HELD: std::cell::Cell<HWND> = const { std::cell::Cell::new(std::ptr::null_mut()) };
}

unsafe fn run() {
    unsafe {
        // Out-of-context: Windows calls back on this thread's message loop.
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(foreground_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );
        foreground_changed(std::ptr::null_mut(), 0, GetForegroundWindow(), 0, 0, 0, 0);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY && msg.wParam == HOTKEY as usize {
                let dialog = GetForegroundWindow();
                if is_file_dialog(dialog) {
                    let folder = FOLDER.lock().unwrap().clone();
                    // Nothing to jump to while Seek shows search results.
                    if let Some(folder) = folder.filter(|f| f.is_dir()) {
                        jump(dialog, &folder);
                    }
                }
            }
            DispatchMessageW(&msg);
        }
    }
}

/// Holds Ctrl+G exactly while a file dialog is the foreground window.
unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    hwnd: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    unsafe {
        let dialog = is_file_dialog(hwnd);
        let held = !HELD.get().is_null();
        if dialog && !held {
            if RegisterHotKey(std::ptr::null_mut(), HOTKEY, MOD_CONTROL | MOD_NOREPEAT, VK_G) != 0 {
                HELD.set(hwnd);
            }
        } else if !dialog && held {
            UnregisterHotKey(std::ptr::null_mut(), HOTKEY);
            HELD.set(std::ptr::null_mut());
        }
    }
}

fn class(hwnd: HWND) -> String {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// A common Open or Save dialog: a dialog box holding Windows' file view
/// (current style) or the classic file name box (control 1148 or 1152).
fn is_file_dialog(hwnd: HWND) -> bool {
    if hwnd.is_null() || class(hwnd) != "#32770" {
        return false;
    }
    unsafe {
        let view = windows_sys::core::w!("DUIViewWndClassName");
        !FindWindowExW(hwnd, std::ptr::null_mut(), view, std::ptr::null()).is_null()
            || !GetDlgItem(hwnd, 1148).is_null()
            || !GetDlgItem(hwnd, 1152).is_null()
    }
}

/// The dialog's file name box: a visible edit inside a combo box (current
/// style and classic Open), or the classic Save dialog's plain edit.
fn name_box(dialog: HWND) -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> i32 {
        unsafe {
            if class(hwnd) == "Edit"
                && IsWindowVisible(hwnd) != 0
                && class(GetParent(hwnd)) == "ComboBox"
            {
                *(found as *mut HWND) = hwnd;
                return 0;
            }
        }
        1
    }
    let mut found: HWND = std::ptr::null_mut();
    unsafe {
        EnumChildWindows(dialog, Some(each), &mut found as *mut HWND as LPARAM);
        if found.is_null() {
            let classic = GetDlgItem(dialog, 1152);
            if !classic.is_null() && class(classic) == "Edit" {
                found = classic;
            }
        }
    }
    (!found.is_null()).then_some(found)
}

/// Sends a message to another app's window without hanging on it.
fn send(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> usize {
    let mut result = 0;
    unsafe {
        SendMessageTimeoutW(hwnd, msg, wparam, lparam, SMTO_ABORTIFHUNG, 500, &mut result);
    }
    result
}

fn text(hwnd: HWND) -> Vec<u16> {
    let len = send(hwnd, WM_GETTEXTLENGTH, 0, 0).min(32_767);
    let mut buf = vec![0u16; len + 1];
    let copied = send(hwnd, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as LPARAM).min(len);
    buf.truncate(copied);
    buf
}

fn set_text(hwnd: HWND, value: &[u16]) {
    let mut value = value.to_vec();
    value.push(0);
    send(hwnd, WM_SETTEXT, 0, value.as_ptr() as LPARAM);
}

/// What goes in the name box to navigate: the folder with a closing
/// backslash, which the dialog always takes as a place to go.
pub(crate) fn typed(folder: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    let mut wide: Vec<u16> = folder.as_os_str().encode_wide().collect();
    if wide.last() != Some(&(b'\\' as u16)) {
        wide.push(b'\\' as u16);
    }
    wide
}

fn jump(dialog: HWND, folder: &Path) {
    let Some(edit) = name_box(dialog) else {
        return;
    };
    let before = text(edit);
    set_text(edit, &typed(folder));
    // The Open (or Save) button: with a folder in the box it opens the folder.
    send(dialog, WM_COMMAND, IDOK_BUTTON, 0);
    // A Save dialog's suggested name is worth keeping; an Open dialog's box
    // was usually empty and stays so.
    if !before.is_empty() {
        std::thread::sleep(std::time::Duration::from_millis(120));
        if let Some(edit) = name_box(dialog) {
            set_text(edit, &before);
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_typed_folder_ends_in_one_backslash() {
        let as_text = |p: &str| String::from_utf16(&super::typed(std::path::Path::new(p))).unwrap();
        assert_eq!(as_text(r"C:\Users\me\Downloads"), r"C:\Users\me\Downloads\");
        assert_eq!(as_text(r"D:\"), r"D:\");
    }
}
