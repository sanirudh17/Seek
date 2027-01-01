//! Shared executable resources also identify the native window and taskbar.
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// MAKEINTRESOURCE(1) is an integer resource identifier, never a dereferenced pointer.
#[allow(clippy::manual_dangling_ptr)]
pub fn apply(window: &gpui::Window) {
    let Some(hwnd) = crate::instance::hwnd(window) else {
        return;
    };
    unsafe {
        let module = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as *mut core::ffi::c_void;
        // Not LR_SHARED: that returns whichever size was loaded first, so the
        // taskbar preview drew an icon made for another size, jagged. The two
        // icons live as long as the window, which is as long as Seek.
        let dpi = GetDpiForWindow(hwnd).max(96);
        for (kind, logical_size) in [(ICON_SMALL, 16u32), (ICON_BIG, 32u32)] {
            let size = (logical_size * dpi / 96) as i32;
            let icon = LoadImageW(
                module,
                1usize as *const u16,
                IMAGE_ICON,
                size,
                size,
                0,
            );
            if !icon.is_null() {
                SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
            }
        }
    }
}

/// Tells Windows once per version that Seek's icon may have changed. WHY: the
/// taskbar and Start keep their own copy of an app's icon and went on showing
/// the old one after an update. `data` remembers the version already told.
pub fn announce_once(data: &std::path::Path) {
    let mark = data.join("icon-version.txt");
    let version = env!("CARGO_PKG_VERSION");
    if std::fs::read_to_string(&mark).is_ok_and(|v| v.trim() == version) {
        return;
    }
    announce();
    let _ = std::fs::write(mark, version);
}

/// Names Seek's files and shortcuts as changed, so their icons are read again.
pub fn announce() {
    use windows_sys::Win32::UI::Shell::*;
    let Ok(exe) = std::env::current_exe() else { return };
    let Some(folder) = exe.parent() else { return };
    let mut changed = vec![folder.join("seek.ico"), exe.clone()];
    // Only an installed Seek has shortcuts of its own.
    let Ok(manifest) = std::fs::read_to_string(folder.join("install-manifest.json")) else { return };
    changed.extend(shortcuts(&manifest));
    for path in changed.iter().filter(|p| p.exists()) {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        unsafe {
            SHChangeNotify(SHCNE_UPDATEITEM as i32, SHCNF_PATHW | SHCNF_FLUSH, wide.as_ptr().cast(), std::ptr::null());
        }
    }
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST | SHCNF_FLUSH, std::ptr::null(), std::ptr::null());
    }
}

/// The shortcuts the installer recorded.
fn shortcuts(manifest: &str) -> Vec<std::path::PathBuf> {
    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(manifest) else { return vec![] };
    ["start_shortcut", "desktop_shortcut"]
        .iter()
        .filter_map(|key| manifest[*key].as_str().map(Into::into))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_shortcuts_the_installer_made_are_named() {
        let manifest = r#"{"start_shortcut":"C:\\a\\Seek.lnk","desktop_shortcut":null}"#;
        assert_eq!(super::shortcuts(manifest), [std::path::PathBuf::from(r"C:\a\Seek.lnk")]);
        assert!(super::shortcuts("not json").is_empty());
    }
}
