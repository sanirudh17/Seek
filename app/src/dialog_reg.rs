//! Seek as other apps' Open and Save dialogs, part of being the default file
//! manager: registers seek_dialog.dll (crates/seek-dialog) as the COM server
//! of Windows' FileOpenDialog and FileSaveDialog classes for this user only
//! (HKCU, no administrator). Apps running as administrator and 32-bit apps
//! keep Windows' own dialog.
//!
//! After rustyfiles (MIT, gelenmedya/rustyfiles, crates/rf-win/src/dialog_reg.rs).
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ, RegCloseKey,
    RegCreateKeyExW, RegDeleteTreeW, RegGetValueW, RegSetValueExW,
};

pub const CLASSES: &str = r"Software\Classes";
const CLSIDS: [&str; 2] = [
    "{DC1C5A9C-E88A-4dde-A5A1-60F82A20AEF7}",
    "{C0B4E2F3-BA21-4773-8DBA-335EC946EB8B}",
];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn server_key(root: &str, clsid: &str) -> String {
    format!(r"{root}\CLSID\{clsid}\InprocServer32")
}

fn get(key: &str, value: &str) -> Option<String> {
    // (bound here: a temporary's pointer would dangle during the call)
    let (key, value_name) = (wide(key), wide(value));
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            if value.is_empty() { std::ptr::null() } else { value_name.as_ptr() },
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    (status == ERROR_SUCCESS).then(|| {
        let len = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buf[..len.min(buf.len())])
    })
}

fn set(key: &str, value: &str, data: &str) -> Result<(), String> {
    let mut handle: HKEY = std::ptr::null_mut();
    let key_name = wide(key);
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            key_name.as_ptr(),
            0,
            std::ptr::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            std::ptr::null(),
            &mut handle,
            std::ptr::null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        return Err(format!("Cannot write {key} (error {status})."));
    }
    let (data, value_name) = (wide(data), wide(value));
    let status = unsafe {
        RegSetValueExW(
            handle,
            if value.is_empty() { std::ptr::null() } else { value_name.as_ptr() },
            0,
            REG_SZ,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };
    unsafe {
        RegCloseKey(handle);
    }
    (status == ERROR_SUCCESS)
        .then_some(())
        .ok_or_else(|| format!("Cannot write {key} (error {status})."))
}

fn registered(root: &str, clsid: &str) -> Option<String> {
    get(&server_key(root, clsid), "")
}

/// The DLL, built by build.rs and carried inside seek.exe (empty where it
/// could not be built). Shipped as a file of its own, Seek 1.2.2's updater
/// would refuse the package.
const EMBEDDED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/seek_dialog.dll"));

/// One of Seek's copies: seek_dialog.dll or seek_dialog-<hash>.dll.
fn ours(path: &str) -> bool {
    let name = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.starts_with("seek_dialog") && name.ends_with(".dll")
}

/// Where Seek writes its DLL. Apps keep a DLL they used loaded, so it can't
/// be replaced in place: each version writes a copy named after its contents
/// and the registration moves to it; old copies go once nothing uses them.
fn dialog_dir() -> Option<std::path::PathBuf> {
    Some(std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Seek").join("Dialog"))
}

/// Writes this version's DLL and, beside it, which seek.exe it starts.
fn install() -> Result<std::path::PathBuf, String> {
    use sha2::{Digest, Sha256};
    if EMBEDDED.is_empty() {
        return Err("this build of Seek has no dialog DLL".into());
    }
    let dir = dialog_dir().ok_or("no local app data folder")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let hash = format!("{:x}", Sha256::digest(EMBEDDED));
    let dll = dir.join(format!("seek_dialog-{}.dll", &hash[..12]));
    if std::fs::read(&dll).ok().as_deref() != Some(EMBEDDED) {
        let part = dir.join(format!("seek_dialog-{}.part", &hash[..12]));
        std::fs::write(&part, EMBEDDED).map_err(|e| e.to_string())?;
        std::fs::rename(&part, &dll).map_err(|e| e.to_string())?;
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy().into_owned();
    let sidecar = dir.join("seek-exe.txt");
    if std::fs::read_to_string(&sidecar).ok().as_deref() != Some(exe.as_str()) {
        std::fs::write(&sidecar, &exe).map_err(|e| e.to_string())?;
    }
    // Older copies, where no app still has one loaded.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for path in entries.flatten().map(|e| e.path()) {
            if path != dll && ours(&path.to_string_lossy()) {
                let _ = std::fs::remove_file(path);
            }
        }
    }
    Ok(dll)
}

/// Seek takes, or gives back, other apps' Open and Save dialogs.
pub fn set_enabled(on: bool) -> Result<(), String> {
    if on {
        let dll = install()?;
        enable(&dll.to_string_lossy(), CLASSES)
    } else {
        disable(CLASSES);
        Ok(())
    }
}

/// At start-up of an installed Seek: as the default file manager it shows the
/// dialogs too, from this version's DLL. A registration whose DLL is gone is
/// removed: it would break every app's dialog.
pub fn sync(default_file_manager: bool) {
    if !(default_file_manager && set_enabled(true).is_ok()) {
        heal(CLASSES);
    }
}

/// Points both classes at `dll`.
fn enable(dll: &str, root: &str) -> Result<(), String> {
    if !std::path::Path::new(dll).is_file() {
        return Err(format!("{dll} is missing"));
    }
    for clsid in CLSIDS {
        let key = server_key(root, clsid);
        set(&key, "", dll)?;
        set(&key, "ThreadingModel", "Apartment")?;
    }
    Ok(())
}

/// Removes Seek's registrations (Windows' own dialog comes back); another
/// program's stays.
fn disable(root: &str) {
    for clsid in CLSIDS {
        if registered(root, clsid).is_some_and(|p| ours(&p)) {
            let key = wide(&format!(r"{root}\CLSID\{clsid}"));
            unsafe {
                RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr());
            }
        }
    }
}

/// Removes a registration of Seek's whose DLL is gone.
fn heal(root: &str) {
    let dangling = CLSIDS
        .iter()
        .filter_map(|c| registered(root, c))
        .any(|p| ours(&p) && !std::path::Path::new(&p).is_file());
    if dangling {
        disable(root);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_enabled(root: &str) -> bool {
        CLSIDS.iter().all(|c| registered(root, c).is_some_and(|p| ours(&p)))
    }

    #[test]
    fn enable_disable_and_heal_in_a_scratch_key() {
        let base = format!(r"Software\seek-dialog-test-{}", std::process::id());
        let root = format!(r"{base}\Classes");
        let dir = tempfile::tempdir().unwrap();
        let dll = dir.path().join("seek_dialog-0123456789ab.dll");
        std::fs::write(&dll, b"x").unwrap();
        let dll = dll.to_string_lossy().into_owned();
        assert!(!is_enabled(&root));
        enable(&dll, &root).unwrap();
        assert!(is_enabled(&root));
        assert_eq!(get(&server_key(&root, CLSIDS[1]), "ThreadingModel").as_deref(), Some("Apartment"));
        heal(&root);
        assert!(is_enabled(&root), "a working registration stays");
        // Gone: the registration goes rather than breaking every dialog.
        std::fs::remove_file(&dll).unwrap();
        heal(&root);
        assert!(!is_enabled(&root) && registered(&root, CLSIDS[0]).is_none());
        // Another program's server stays.
        set(&server_key(&root, CLSIDS[0]), "", r"C:\Other\dialog.dll").unwrap();
        disable(&root);
        assert!(registered(&root, CLSIDS[0]).is_some());
        let base = wide(&base);
        unsafe {
            RegDeleteTreeW(HKEY_CURRENT_USER, base.as_ptr());
        }
    }

    #[test]
    fn seeks_copies_are_recognised_and_others_are_not() {
        assert!(ours(r"C:\Users\a\AppData\Local\Seek\Dialog\seek_dialog-0123456789ab.dll"));
        assert!(ours(r"C:\Program Files\Seek\SEEK_DIALOG.DLL"));
        assert!(!ours(r"C:\Windows\System32\comdlg32.dll"));
        assert!(!ours(r"C:\Other\dialog.dll"));
    }
}
