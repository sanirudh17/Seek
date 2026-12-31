//! "Show in folder" from other apps when Seek is the default file manager,
//! with nothing of Seek running beforehand.
//!
//! WHY: apps ask Windows for this with SHOpenFolderAndSelectItems (Electron,
//! browsers, editors). Windows starts the default file manager on the folder,
//! as `seek.exe --open <folder>`, then waits for a window that says it shows
//! that folder and tells it which item to select. A file manager that never
//! says so leaves the app waiting for 20 seconds, and the item is never
//! selected. So for a few seconds after such a start Seek answers for that
//! folder in Windows' list of shell windows, only to be told the item.
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{E_NOTIMPL, HWND, LPARAM, LRESULT, RECT, S_FALSE, SHANDLE_PTR, VARIANT_BOOL, WPARAM},
        System::{
            Com::{
                CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
                DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, IDispatch, IDispatch_Impl, IServiceProvider,
                IServiceProvider_Impl, IStream, ITypeInfo,
            },
            Com::StructuredStorage::{InitPropVariantFromBuffer, PropVariantToVariant},
            Ole::{IOleWindow_Impl, OLEMENUGROUPWIDTHS},
            Threading::GetCurrentThreadId,
            Variant::VARIANT,
        },
        UI::{
            Controls::{LPFNSVADDPROPSHEETPAGE, TBBUTTON},
            Shell::{
                _SVGIO, Common::ITEMIDLIST, FOLDERSETTINGS, ILCombine, ILCreateFromPathW, ILFree, ILGetSize, ILIsEqual, IShellBrowser,
                IShellBrowser_Impl, IShellView, IShellView_Impl, IShellWindows, IWebBrowser_Impl, IWebBrowserApp, IWebBrowserApp_Impl, SHGetPathFromIDListW,
                SHParseDisplayName, SWC_BROWSER, ShellWindows,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, HMENU, MSG, MWMO_INPUTAVAILABLE,
                MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, QS_ALLINPUT, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
            },
        },
    },
    core::{BOOL, BSTR, GUID, HRESULT, IUnknown, IUnknownImpl, Interface, PCWSTR, Ref, Result, implement},
};

/// How long to answer. Windows looks again every fraction of a second, so a
/// request that comes at all comes at once.
const WAIT: Duration = Duration::from_secs(5);

/// Windows takes only something that looks like a browser window for one of
/// its folder windows, so that is what this says it is.
#[implement(IWebBrowserApp, IServiceProvider, IShellBrowser, IShellView)]
struct Answer {
    window: HWND,
    folder: *const ITEMIDLIST,
    item: Rc<RefCell<Option<PathBuf>>>,
}

impl IServiceProvider_Impl for Answer_Impl {
    fn QueryService(&self, _: *const GUID, wanted: *const GUID, out: *mut *mut core::ffi::c_void) -> Result<()> {
        unsafe { self.to_interface::<IUnknown>().query(wanted, out).ok() }
    }
}
impl IOleWindow_Impl for Answer_Impl {
    fn GetWindow(&self) -> Result<HWND> {
        Ok(self.window)
    }
    fn ContextSensitiveHelp(&self, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
impl IDispatch_Impl for Answer_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(
        &self,
        _: i32,
        _: *const GUID,
        _: u32,
        _: DISPATCH_FLAGS,
        _: *const DISPPARAMS,
        _: *mut VARIANT,
        _: *mut EXCEPINFO,
        _: *mut u32,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
impl IWebBrowser_Impl for Answer_Impl {
    fn GoBack(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GoForward(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GoHome(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GoSearch(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Navigate(&self, _: &BSTR, _: *const VARIANT, _: *const VARIANT, _: *const VARIANT, _: *const VARIANT) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Refresh(&self) -> Result<()> {
        Ok(())
    }
    fn Refresh2(&self, _: *const VARIANT) -> Result<()> {
        Ok(())
    }
    fn Stop(&self) -> Result<()> {
        Ok(())
    }
    fn Application(&self) -> Result<IDispatch> {
        Ok(self.to_interface::<IWebBrowserApp>().into())
    }
    fn Parent(&self) -> Result<IDispatch> {
        Ok(self.to_interface::<IWebBrowserApp>().into())
    }
    fn Container(&self) -> Result<IDispatch> {
        Ok(self.to_interface::<IWebBrowserApp>().into())
    }
    fn Document(&self) -> Result<IDispatch> {
        Ok(self.to_interface::<IWebBrowserApp>().into())
    }
    fn TopLevelContainer(&self) -> Result<VARIANT_BOOL> {
        Ok(true.into())
    }
    fn Type(&self) -> Result<BSTR> {
        Ok("Seek".into())
    }
    fn Left(&self) -> Result<i32> {
        Ok(0)
    }
    fn SetLeft(&self, _: i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Top(&self) -> Result<i32> {
        Ok(0)
    }
    fn SetTop(&self, _: i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Width(&self) -> Result<i32> {
        Ok(0)
    }
    fn SetWidth(&self, _: i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Height(&self) -> Result<i32> {
        Ok(0)
    }
    fn SetHeight(&self, _: i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn LocationName(&self) -> Result<BSTR> {
        Ok(BSTR::new())
    }
    fn LocationURL(&self) -> Result<BSTR> {
        Ok(BSTR::new())
    }
    fn Busy(&self) -> Result<VARIANT_BOOL> {
        Ok(false.into())
    }
}
impl IWebBrowserApp_Impl for Answer_Impl {
    fn Quit(&self) -> Result<()> {
        Ok(())
    }
    fn ClientToWindow(&self, _: *mut i32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn PutProperty(&self, _: &BSTR, _: &VARIANT) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetProperty(&self, _: &BSTR) -> Result<VARIANT> {
        Err(E_NOTIMPL.into())
    }
    fn Name(&self) -> Result<BSTR> {
        Ok("Seek".into())
    }
    fn HWND(&self) -> Result<SHANDLE_PTR> {
        Ok(SHANDLE_PTR(self.window.0 as isize))
    }
    fn FullName(&self) -> Result<BSTR> {
        Ok("Seek".into())
    }
    fn Path(&self) -> Result<BSTR> {
        Ok(BSTR::new())
    }
    fn Visible(&self) -> Result<VARIANT_BOOL> {
        Ok(false.into())
    }
    fn SetVisible(&self, _: VARIANT_BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn StatusBar(&self) -> Result<VARIANT_BOOL> {
        Ok(false.into())
    }
    fn SetStatusBar(&self, _: VARIANT_BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn MenuBar(&self) -> Result<VARIANT_BOOL> {
        Ok(false.into())
    }
    fn SetMenuBar(&self, _: VARIANT_BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn FullScreen(&self) -> Result<VARIANT_BOOL> {
        Ok(false.into())
    }
    fn SetFullScreen(&self, _: VARIANT_BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn StatusText(&self) -> Result<BSTR> {
        Ok(BSTR::new())
    }
    fn SetStatusText(&self, _: &BSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn ToolBar(&self) -> Result<i32> {
        Ok(0)
    }
    fn SetToolBar(&self, _: i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
impl IShellBrowser_Impl for Answer_Impl {
    fn InsertMenusSB(&self, _: HMENU, _: *mut OLEMENUGROUPWIDTHS) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetMenuSB(&self, _: HMENU, _: isize, _: HWND) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn RemoveMenusSB(&self, _: HMENU) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetStatusTextSB(&self, _: &PCWSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn EnableModelessSB(&self, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn TranslateAcceleratorSB(&self, _: *const MSG, _: u16) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn BrowseObject(&self, _: *const ITEMIDLIST, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetViewStateStream(&self, _: u32) -> Result<IStream> {
        Err(E_NOTIMPL.into())
    }
    fn GetControlWindow(&self, _: u32) -> Result<HWND> {
        Err(E_NOTIMPL.into())
    }
    fn SendControlMsg(&self, _: u32, _: u32, _: WPARAM, _: LPARAM, _: *mut LRESULT) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn QueryActiveShellView(&self) -> Result<IShellView> {
        Ok(self.to_interface())
    }
    fn OnViewWindowActive(&self, _: Ref<IShellView>) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SetToolbarItems(&self, _: *const TBBUTTON, _: u32, _: u32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
impl IShellView_Impl for Answer_Impl {
    fn TranslateAccelerator(&self, _: *const MSG) -> HRESULT {
        S_FALSE
    }
    fn EnableModeless(&self, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn UIActivate(&self, _: u32) -> Result<()> {
        Ok(())
    }
    fn Refresh(&self) -> Result<()> {
        Ok(())
    }
    fn CreateViewWindow(
        &self,
        _: Ref<IShellView>,
        _: *const FOLDERSETTINGS,
        _: Ref<IShellBrowser>,
        _: *const RECT,
    ) -> Result<HWND> {
        Err(E_NOTIMPL.into())
    }
    fn DestroyViewWindow(&self) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetCurrentInfo(&self) -> Result<FOLDERSETTINGS> {
        Err(E_NOTIMPL.into())
    }
    fn AddPropertySheetPages(&self, _: u32, _: LPFNSVADDPROPSHEETPAGE, _: LPARAM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn SaveViewState(&self) -> Result<()> {
        Ok(())
    }
    /// The item, named relative to the folder. Only the first is taken.
    fn SelectItem(&self, item: *const ITEMIDLIST, _: u32) -> Result<()> {
        if item.is_null() {
            return Ok(());
        }
        let path = unsafe {
            let whole = ILCombine(Some(self.folder), Some(item));
            let path = path_of(whole);
            ILFree(Some(whole));
            path
        };
        if let Some(path) = path {
            self.item.borrow_mut().get_or_insert(path);
        }
        Ok(())
    }
    fn GetItemObject(&self, _: &_SVGIO, _: *const GUID, _: *mut *mut core::ffi::c_void) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

unsafe fn path_of(item: *const ITEMIDLIST) -> Option<PathBuf> {
    // Long paths come back cut or not at all: then only the folder opens.
    let mut buffer = [0u16; 260];
    if !unsafe { SHGetPathFromIDListW(item, &mut buffer) }.as_bool() {
        return None;
    }
    let end = buffer.iter().position(|c| *c == 0)?;
    use std::os::windows::ffi::OsStringExt;
    (end > 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&buffer[..end])))
}

/// One folder's entry in the list of shell windows, gone when dropped.
struct Entry {
    windows: IShellWindows,
    cookies: Vec<i32>,
}
impl Drop for Entry {
    fn drop(&mut self) {
        for cookie in &self.cookies {
            let _ = unsafe { self.windows.Revoke(*cookie) };
        }
    }
}

unsafe fn enter(
    windows: &IShellWindows,
    place: *const ITEMIDLIST,
    window: HWND,
    item: &Rc<RefCell<Option<PathBuf>>>,
) -> Result<Entry> {
    unsafe {
        let mut entry = Entry { windows: windows.clone(), cookies: Vec::new() };
        let me: IWebBrowserApp = Answer { window, folder: place, item: item.clone() }.into();
        let place = InitPropVariantFromBuffer(place.cast(), ILGetSize(Some(place)))?;
        let place = PropVariantToVariant(&place)?;
        // Announced first and then filled in, as Explorer's own windows are.
        // Registering usually completes the announced one under one number.
        let pending = windows.RegisterPending(GetCurrentThreadId() as i32, &place, &VARIANT::default(), SWC_BROWSER)?;
        entry.cookies.push(pending);
        let cookie = windows.Register(&me, window.0 as i32, SWC_BROWSER)?;
        if cookie != pending {
            entry.cookies.push(cookie);
        }
        windows.OnNavigate(cookie, &place)?;
        Ok(entry)
    }
}

/// Answers for `folder` and returns the item an app wants shown in it, or
/// `None` when the folder was simply opened. Blocks its thread meanwhile.
fn asked_item(folder: &Path) -> Result<Option<PathBuf>> {
    use std::os::windows::ffi::OsStrExt;
    let name: Vec<u16> = folder.as_os_str().encode_wide().chain(Some(0)).collect();
    let name = PCWSTR(name.as_ptr());
    unsafe {
        // WHY two: Windows names a folder inside the user's own in two ways,
        // through This PC and through the user's folder, and does not see
        // them as the same place. Apps ask with either.
        let mut parsed = std::ptr::null_mut();
        let _ = SHParseDisplayName(name, None, &mut parsed, 0, None);
        let mut places = [parsed, ILCreateFromPathW(name)].to_vec();
        places.retain(|place| !place.is_null());
        if let [a, b] = places[..] {
            if ILIsEqual(a, b).as_bool() {
                ILFree(places.pop().map(|place| place.cast_const()));
            }
        }
        let result = wait_for_item(&places);
        for place in places {
            ILFree(Some(place));
        }
        result
    }
}

unsafe fn wait_for_item(places: &[*mut ITEMIDLIST]) -> Result<Option<PathBuf>> {
    unsafe {
        let windows: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_ALL)?;
        let item = Rc::new(RefCell::new(None));
        let mut held = Vec::new();
        for place in places {
            // A window each: Windows keeps one place for a window.
            let window = Hidden::new()?;
            if let Ok(entry) = enter(&windows, *place, window.0, &item) {
                held.push((entry, window));
            }
        }
        let started = Instant::now();
        // Several items arrive one after another: a moment more once one has.
        let mut until = WAIT;
        while !held.is_empty() && started.elapsed() < until {
            let left = (until - started.elapsed()).as_millis() as u32;
            MsgWaitForMultipleObjectsEx(None, left.min(200), QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            if item.borrow().is_some() && until == WAIT {
                until = started.elapsed() + Duration::from_millis(250);
            }
        }
        drop(held);
        Ok(item.take())
    }
}

/// The window an entry stands for. It is never shown.
struct Hidden(HWND);
impl Hidden {
    fn new() -> Result<Self> {
        unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                windows::core::w!("STATIC"),
                windows::core::w!("Seek folder"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                None,
                None,
            )
            .map(Self)
        }
    }
}
impl Drop for Hidden {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// Starts answering for `folder` at once, on a thread of its own.
pub fn listen(folder: PathBuf) -> std::thread::JoinHandle<Option<PathBuf>> {
    std::thread::spawn(move || unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let item = asked_item(&folder).ok().flatten().filter(|item| item.exists());
        if ready {
            CoUninitialize();
        }
        item
    })
}

#[cfg(test)]
mod tests {
    /// Run as the default folder command by a script that then asks Windows
    /// to show an item (SHOpenFolderAndSelectItems); it has no window.
    #[test]
    #[ignore = "needs a script that makes it the folder command for a moment"]
    fn windows_names_the_item() {
        let folder = std::env::var_os("SEEK_ASK_FOLDER").unwrap();
        let started = std::time::Instant::now();
        let item = super::listen(folder.into()).join().unwrap();
        std::fs::write(
            std::env::var_os("SEEK_ASK_OUT").unwrap(),
            format!("{item:?} after {} ms", started.elapsed().as_millis()),
        )
        .unwrap();
        assert!(item.is_some());
    }
}
