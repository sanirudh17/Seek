//! Loads seek_dialog.dll straight from a build folder (nothing registered)
//! and shows its Open, Save or folder dialog as an app would, then prints
//! what came back. The DLL starts the seek.exe beside it with `--pick`.
//!
//!   probe <dll> open|multi|save|folder [start folder]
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
        match dialog.Show(None) {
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
    }
    Ok(())
}
