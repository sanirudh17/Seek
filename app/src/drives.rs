//! The drives and devices this PC has right now, named as Windows names them,
//! and word of one being plugged in or taken out. Waiting for that word costs
//! nothing: a hidden window sleeps until Windows sends it.
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Disk,
    /// A USB stick or disk, or a memory card.
    Plugged,
    Disc,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    pub path: PathBuf,
    /// "Windows (C:)".
    pub name: String,
    pub kind: Kind,
}
/// A phone or camera: no drive letter, so Windows' own window shows its files.
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub name: String,
    address: String,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

/// Every drive on this PC but network ones, which can keep a caller waiting.
/// A card reader or disc drive with nothing in it is left out.
pub fn list() -> Vec<Drive> {
    use windows_sys::Win32::{
        Foundation::GetLastError,
        Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW},
        System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode},
    };
    let mut before = 0;
    // No "insert a disk" box.
    unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, &mut before) };
    let found = crate::backend::drives()
        .into_iter()
        .filter_map(|path| {
            let root = path.to_string_lossy().into_owned();
            let name = wide(&root);
            let kind = match unsafe { GetDriveTypeW(name.as_ptr()) } {
                2 => Kind::Plugged,
                3 if on_usb(&root) => Kind::Plugged,
                3 | 6 => Kind::Disk,
                5 => Kind::Disc,
                _ => return None,
            };
            let none = std::ptr::null_mut();
            let ready = unsafe {
                GetVolumeInformationW(name.as_ptr(), std::ptr::null_mut(), 0, none, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), 0)
            } != 0;
            // 21 and 1112: nothing in it. Any other trouble (a locked drive)
            // is the drive's own to tell when it is opened.
            if !ready && matches!(unsafe { GetLastError() }, 21 | 1112) {
                return None;
            }
            Some(Drive { name: shown_name(&root), path, kind })
        })
        .collect();
    unsafe { SetThreadErrorMode(before, std::ptr::null_mut()) };
    found
}

/// What File Explorer calls it.
fn shown_name(root: &str) -> String {
    use windows_sys::Win32::UI::Shell::{SHFILEINFOW, SHGFI_DISPLAYNAME, SHGetFileInfoW};
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<SHFILEINFOW>() as u32;
    let read = unsafe { SHGetFileInfoW(wide(root).as_ptr(), 0, &mut info, size, SHGFI_DISPLAYNAME) };
    let end = info.szDisplayName.iter().position(|c| *c == 0).unwrap_or(0);
    let name = String::from_utf16_lossy(&info.szDisplayName[..end]);
    if read == 0 || name.is_empty() { root.to_string() } else { name }
}

/// USB disks call themselves fixed; how they are connected tells.
fn on_usb(root: &str) -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{BusTypeMmc, BusTypeSd, BusTypeUsb, CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
        System::{
            IO::DeviceIoControl,
            Ioctl::{IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_QUERY},
        },
    };
    unsafe {
        let volume = wide(&format!(r"\\.\{}", root.trim_end_matches('\\')));
        // Asks about the device only: no access to what is on it.
        let device = CreateFileW(volume.as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, std::ptr::null(), OPEN_EXISTING, 0, std::ptr::null_mut());
        if device == INVALID_HANDLE_VALUE {
            return false;
        }
        let query: STORAGE_PROPERTY_QUERY = std::mem::zeroed();
        let mut about: STORAGE_DEVICE_DESCRIPTOR = std::mem::zeroed();
        let mut read = 0;
        let ok = DeviceIoControl(
            device,
            IOCTL_STORAGE_QUERY_PROPERTY,
            (&raw const query).cast(),
            std::mem::size_of_val(&query) as u32,
            (&raw mut about).cast(),
            std::mem::size_of_val(&about) as u32,
            &mut read,
            std::ptr::null_mut(),
        );
        CloseHandle(device);
        ok != 0 && [BusTypeUsb, BusTypeSd, BusTypeMmc].contains(&about.BusType)
    }
}

/// Phones and cameras, which This PC lists beside the drives.
pub fn devices() -> Vec<Device> {
    use windows::Win32::{
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            SystemServices::{SFGAO_FILESYSTEM, SFGAO_FOLDER},
        },
        UI::Shell::{
            BHID_EnumItems, FOLDERID_ComputerFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN,
            SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
        },
    };
    let mut found = vec![];
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let text = |item: &IShellItem, form: SIGDN| {
            let name = item.GetDisplayName(form).ok()?;
            let text = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as _));
            text
        };
        let items = SHGetKnownFolderItem::<IShellItem>(&FOLDERID_ComputerFolder, KF_FLAG_DEFAULT, None)
            .and_then(|pc| pc.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems));
        if let Ok(items) = items {
            for _ in 0..64 {
                let mut next = [None];
                if items.Next(&mut next, None).is_err() {
                    break;
                }
                let [Some(item)] = next else { break };
                let kind = item.GetAttributes(SFGAO_FOLDER | SFGAO_FILESYSTEM).unwrap_or_default();
                if kind.contains(SFGAO_FOLDER)
                    && !kind.contains(SFGAO_FILESYSTEM)
                    && let (Some(name), Some(address)) = (text(&item, SIGDN_NORMALDISPLAY), text(&item, SIGDN_DESKTOPABSOLUTEPARSING))
                    // Its address names the device it is, unlike other extras there.
                    && address.contains(r"\\?\")
                {
                    found.push(Device { name, address });
                }
            }
        }
        if ready {
            CoUninitialize();
        }
    }
    found
}
impl Device {
    pub fn open(&self) -> Result<(), String> {
        std::process::Command::new("explorer.exe").arg(&self.address).spawn().map(|_| ()).map_err(|e| e.to_string())
    }
}

/// Whether `path` is a drive itself ("E:\").
pub fn is_drive(path: &Path) -> bool {
    let text = path.as_os_str().as_encoded_bytes();
    text.len() == 3 && text[0].is_ascii_alphabetic() && text.ends_with(b":\\")
}

/// Word each time something is plugged in, taken out or given a letter.
pub fn changes() -> async_channel::Receiver<()> {
    use std::sync::OnceLock;
    use windows_sys::Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::WindowsAndMessaging::*,
    };
    static SEND: OnceLock<async_channel::Sender<()>> = OnceLock::new();
    unsafe extern "system" fn heard(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if message == WM_DEVICECHANGE {
            if let Some(send) = SEND.get() {
                let _ = send.try_send(());
            }
            return 1;
        }
        unsafe { DefWindowProcW(window, message, w, l) }
    }
    // One waiting word is enough: whoever hears it looks at everything.
    let (send, receive) = async_channel::bounded(1);
    if SEND.set(send).is_ok() {
        std::thread::spawn(|| unsafe {
            let class = wide("SeekDrives");
            let mut kind: WNDCLASSW = std::mem::zeroed();
            kind.lpfnWndProc = Some(heard);
            kind.lpszClassName = class.as_ptr();
            RegisterClassW(&kind);
            let none = std::ptr::null_mut();
            // Never shown. A message-only window would not be told.
            let window = CreateWindowExW(WS_EX_TOOLWINDOW, class.as_ptr(), std::ptr::null(), WS_POPUP, 0, 0, 0, 0, none, none, none, std::ptr::null());
            if window.is_null() {
                return;
            }
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                DispatchMessageW(&message);
            }
        });
    }
    receive
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_system_drive_is_listed_by_its_windows_name() {
        let system = PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap()));
        let drives = list();
        let drive = drives.iter().find(|d| d.path == system).expect("the system drive");
        assert_eq!(drive.kind, Kind::Disk);
        assert!(drive.name.contains(&std::env::var("SystemDrive").unwrap()), "{}", drive.name);
        assert!(is_drive(&system) && !is_drive(Path::new(r"C:\Users")) && !is_drive(Path::new(r"\\nas\a")));
        println!("{:?} {:?}", drives, devices());
    }
}
