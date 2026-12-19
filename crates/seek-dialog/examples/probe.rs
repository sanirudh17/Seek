//! Loads seek_dialog.dll straight from a build folder (nothing registered)
//! and shows its Open, Save or folder dialog as an app would, then prints
//! what came back. The DLL starts the seek.exe beside it with `--pick`.
//!
//!   probe <dll> open|multi|save|folder|edge [start folder]
//!
//! `edge` is an Open dialog with Edge's extras (an "Upload from mobile" button and a
//! drop-down on Open). With SEEK_PROBE_OWNER set, the dialog gets a window of its own
//! as its owner, as an app's, and the probe says whether that window is in front again
//! once the dialog returns (OWNER IN FRONT).
//!
//! Set SEEK_PICK_DATA to a test profile so the user's own Seek is never used.
//! After rustyfiles' probe (MIT, crates/rf-dialog/examples/probe.rs).
use std::ffi::c_void;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, IClassFactory};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;
use windows::core::{GUID, HRESULT, HSTRING, IUnknown, Interface, w};

type GetClassObject = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;

fn main() -> windows::core::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let dll = args.get(1).expect("probe <dll> open|multi|save|folder [folder]");
    let mode = args.get(2).map_or("open", String::as_str);
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let lib = LoadLibraryW(&HSTRING::from(dll.as_str()))?;
        let get: GetClassObject = std::mem::transmute(GetProcAddress(lib, windows::core::s!("DllGetClassObject")).expect("DllGetClassObject"));
        let clsid = if mode == "save" { FileSaveDialog } else { FileOpenDialog };
        let mut factory = std::ptr::null_mut();
        get(&clsid, &IClassFactory::IID, &mut factory).ok()?;
        let factory = IClassFactory::from_raw(factory);
        let dialog: IFileDialog = factory.CreateInstance::<Option<&IUnknown>, IFileDialog>(None)?;
        if mode == "edge" {
            let custom: IFileDialogCustomize = dialog.cast()?;
            custom.AddPushButton(7, w!("Upload from mobile"))?;
            custom.EnableOpenDropDown(8)?;
            custom.AddControlItem(8, 81, w!("Open"))?;
            custom.AddControlItem(8, 82, w!("Upload from mobile"))?;
        }
        let owner = if std::env::var_os("SEEK_PROBE_OWNER").is_some() { owner_window() } else { Default::default() };
        dialog.SetTitle(w!("Seek dialog probe"))?;
        let filters = [
            COMDLG_FILTERSPEC { pszName: w!("Text files"), pszSpec: w!("*.txt;*.md") },
            COMDLG_FILTERSPEC { pszName: w!("All files"), pszSpec: w!("*.*") },
        ];
        if mode != "folder" {
            dialog.SetFileTypes(&filters)?;
        }
        let mut options = dialog.GetOptions()?;
        match mode {
            "multi" => options |= FOS_ALLOWMULTISELECT,
            "folder" => options |= FOS_PICKFOLDERS,
            "save" => {
                dialog.SetFileName(w!("notes.txt"))?;
                dialog.SetDefaultExtension(w!("txt"))?;
            }
            _ => {}
        }
        dialog.SetOptions(options)?;
        if let Some(folder) = args.get(3) {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(folder.as_str()), None)?;
            dialog.SetFolder(&item)?;
        }
        let started = std::time::Instant::now();
        match dialog.Show(if owner.is_invalid() { None } else { Some(owner) }) {
            Ok(()) => {
                let print = |item: IShellItem| {
                    let path = item.GetDisplayName(SIGDN_FILESYSPATH).unwrap();
                    println!("PICKED {}", path.to_string().unwrap_or_default());
                    CoTaskMemFree(Some(path.0 as *const c_void));
                };
                if let Ok(open) = dialog.cast::<IFileOpenDialog>()
                    && mode != "save"
                {
                    let items = open.GetResults()?;
                    for i in 0..items.GetCount()? {
                        print(items.GetItemAt(i)?);
                    }
                } else {
                    print(dialog.GetResult()?);
                }
                println!("TYPE {}", dialog.GetFileTypeIndex()?);
            }
            Err(error) => println!("CANCELLED {error}"),
        }
        println!("TOOK {} ms", started.elapsed().as_millis());
        if !owner.is_invalid() {
            use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, GetForegroundWindow, MSG, PM_REMOVE, PeekMessageW};
            // (a moment for the activation to land, the messages it brings handled)
            let until = std::time::Instant::now() + std::time::Duration::from_millis(500);
            let mut msg = MSG::default();
            while std::time::Instant::now() < until {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = DispatchMessageW(&msg);
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            println!("OWNER IN FRONT {}", GetForegroundWindow() == owner);
        }
    }
    Ok(())
}

/// A plain visible window, standing in for the app's own (the dialog's owner).
fn owner_window() -> windows::Win32::Foundation::HWND {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe extern "system" fn proc_(h: windows::Win32::Foundation::HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    unsafe {
        let class = w!("SeekProbeOwner");
        let wc = WNDCLASSW { lpfnWndProc: Some(proc_), lpszClassName: class, ..Default::default() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(Default::default(), class, w!("Dialog probe owner"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 100, 100, 640, 400, None, None, None, None).unwrap_or_default();
        let _ = SetForegroundWindow(hwnd);
        hwnd
    }
}
