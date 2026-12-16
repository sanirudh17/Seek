//! The full Windows context menu ("Show more options"), as File Explorer
//! shows it: Send to, Open with, 7-Zip, Git, antivirus and every other shell
//! extension, alongside Seek's own menu.
//!
//! The approach follows rustyfiles (MIT, gelenmedya/rustyfiles,
//! crates/rf-win/src/ctxmenu.rs and sta.rs): one long-lived STA thread owns a
//! hidden window that hosts the popup and forwards the menu messages that
//! fill submenus (IContextMenu2/3); the thread keeps pumping afterwards, so
//! handlers that open windows of their own on it keep working.
use std::{
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::Com::{CoTaskMemFree, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx},
        UI::{
            Shell::{
                CMF_EXPLORE, CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO,
                CMINVOKECOMMANDINFOEX, Common::ITEMIDLIST, IContextMenu, IContextMenu2, IContextMenu3,
                ILFindLastID, IShellFolder, SHBindToObject, SHBindToParent, SHGetDesktopFolder,
                SHParseDisplayName,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, PCSTR, PCWSTR, w},
};

const WM_RUN: u32 = WM_APP + 0x51;
const CMIC_MASK_UNICODE: u32 = 0x4000;

/// What to show a menu for.
#[derive(Clone)]
pub enum Target {
    /// Files and folders (Seek's selection).
    Items(Vec<PathBuf>),
    /// The empty space of a folder.
    Background(PathBuf),
}

struct Request {
    target: Target,
    point: (i32, i32),
    owner: isize,
    extended: bool,
    /// Build the menu and keep it for a show that may follow, without
    /// showing it.
    prepare: bool,
    /// A preparation that waits until then, so moving through files
    /// builds a menu only for where the selection settles.
    not_before: Option<std::time::Instant>,
}

impl Target {
    /// The same items, in any order.
    fn same(&self, other: &Target) -> bool {
        match (self, other) {
            (Target::Background(a), Target::Background(b)) => a == b,
            (Target::Items(a), Target::Items(b)) => {
                let mut a: Vec<_> = a.iter().collect();
                let mut b: Vec<_> = b.iter().collect();
                a.sort();
                b.sort();
                a == b
            }
            _ => false,
        }
    }
}

/// A menu built ahead of being shown: the shell handlers have answered and
/// only showing it is left.
struct Prepared {
    target: Target,
    extended: bool,
    menu: IContextMenu,
    popup: HMENU,
    directory: Option<PathBuf>,
}

impl Drop for Prepared {
    fn drop(&mut self) {
        if !self.popup.is_invalid() {
            unsafe {
                let _ = DestroyMenu(self.popup);
            }
        }
    }
}

/// Where the pointer was when Seek's own menu opened: Show more options
/// opens Windows' menu there, not where its item was clicked.
static MENU_POINT: Mutex<Option<(i32, i32)>> = Mutex::new(None);

struct MenuThread {
    hwnd: isize,
    queue: Mutex<VecDeque<Request>>,
}

static THREAD: OnceLock<MenuThread> = OnceLock::new();

thread_local! {
    /// The open menu's handler, which fills submenus and draws owner-drawn rows.
    static OPEN_MENU: RefCell<Option<(Option<IContextMenu2>, Option<IContextMenu3>)>> =
        const { RefCell::new(None) };
    /// Menus built ahead of time, oldest first, with when they were built.
    static PREPARED: RefCell<VecDeque<(Prepared, std::time::Instant)>> =
        const { RefCell::new(VecDeque::new()) };
}

/// How many built menus are kept: the selection's, the folder's and one more.
const KEEP: usize = 3;
/// A built menu older than this is built again: files and handlers change.
const FRESH: std::time::Duration = std::time::Duration::from_secs(90);
/// How long the selection must rest before its menu is built ahead.
const SETTLE: std::time::Duration = std::time::Duration::from_millis(180);
const SETTLE_TIMER: usize = 1;

/// The selection and folder whose menus were last asked for ahead of time.
static ANTICIPATED: Mutex<(Vec<PathBuf>, Option<PathBuf>)> = Mutex::new((Vec::new(), None));

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
}

static DARK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Windows' menus follow Seek's light or dark appearance, not the system's.
pub fn set_dark(dark: bool) {
    DARK.store(dark, std::sync::atomic::Ordering::Relaxed);
}

/// Dark classic menus. Windows has no public switch for these; Explorer,
/// Notepad++ and Windows Terminal use the same uxtheme exports (by ordinal):
/// 135 SetPreferredAppMode (Windows 10 1903+), 136 FlushMenuThemes and
/// 133 AllowDarkModeForWindow. Missing exports are skipped.
fn theme_menus(host: HWND, dark: bool) {
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    type SetMode = unsafe extern "system" fn(i32) -> i32;
    type Flush = unsafe extern "system" fn();
    type AllowWindow = unsafe extern "system" fn(HWND, i32) -> i32;
    unsafe {
        let Ok(uxtheme) = LoadLibraryW(w!("uxtheme.dll")) else {
            return;
        };
        let ordinal = |n: usize| GetProcAddress(uxtheme, PCSTR(n as *const u8));
        if let Some(allow) = ordinal(133) {
            let allow: AllowWindow = std::mem::transmute(allow);
            allow(host, dark as i32);
        }
        if let Some(set_mode) = ordinal(135) {
            let set_mode: SetMode = std::mem::transmute(set_mode);
            // ForceDark or ForceLight.
            set_mode(if dark { 2 } else { 3 });
        }
        if let Some(flush) = ordinal(136) {
            let flush: Flush = std::mem::transmute(flush);
            flush();
        }
    }
}

/// Shows the Windows menu for `target` at the pointer. Returns at once; the
/// menu and any command chosen from it run on the menu thread.
pub fn show(target: Target, extended: bool) {
    forget_anticipated();
    queue(target, cursor(), extended, false);
}

/// Shows the Windows menu for Show more options: where Seek's menu was
/// opened, so it appears over the item rather than off to one side.
pub fn show_more(target: Target) {
    let point = MENU_POINT.lock().unwrap().take().unwrap_or_else(cursor);
    forget_anticipated();
    queue(target, point, false, false);
}

/// Shell extensions take 0.2-0.7 s to answer for one file, so Windows' menu
/// for the selection and for the open folder is built while nothing waits
/// for it: a right-click (or Show more options) then only shows it. Called
/// on every frame; cheap unless the selection or folder changed.
pub fn anticipate<'a>(selection: impl ExactSizeIterator<Item = &'a PathBuf>, folder: Option<&Path>) {
    // Large selections are rare to right-click and costly to build.
    let mut items: Vec<PathBuf> = if selection.len() <= 16 {
        selection.cloned().collect()
    } else {
        Vec::new()
    };
    items.sort();
    let mut last = ANTICIPATED.lock().unwrap();
    if !items.is_empty() && last.0 != items {
        last.0 = items.clone();
        queue_settled(Target::Items(items));
    }
    if let Some(folder) = folder
        && last.1.as_deref() != Some(folder)
    {
        last.1 = Some(folder.to_path_buf());
        queue_settled(Target::Background(folder.to_path_buf()));
    }
}

/// A shown menu is used up: build the selection's and folder's again.
fn forget_anticipated() {
    *ANTICIPATED.lock().unwrap() = (Vec::new(), None);
}

fn queue_settled(target: Target) {
    // The first menus wait until start-up is over: loading the shell
    // extensions then would slow Seek's first frames.
    static FIRST: OnceLock<std::time::Instant> = OnceLock::new();
    let now = std::time::Instant::now();
    let start = *FIRST.get_or_init(|| now);
    let at = (now + SETTLE).max(start + std::time::Duration::from_millis(1500));
    push(Request {
        target,
        point: (0, 0),
        owner: crate::launch::owner(),
        extended: false,
        prepare: true,
        not_before: Some(at),
    });
}

/// Seek's menu for `target` is opening: start building Windows' menu for it
/// now, so Show more options has it ready. Shell extensions take hundreds of
/// milliseconds to answer.
pub fn prepare(target: Target) {
    let point = cursor();
    *MENU_POINT.lock().unwrap() = Some(point);
    queue(target, point, false, true);
}

fn cursor() -> (i32, i32) {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    (point.x, point.y)
}

fn queue(target: Target, point: (i32, i32), extended: bool, prepare: bool) {
    push(Request {
        target,
        point,
        owner: crate::launch::owner(),
        extended,
        prepare,
        not_before: None,
    });
}

fn push(request: Request) {
    let thread = THREAD.get_or_init(start);
    if thread.hwnd == 0 {
        return;
    }
    {
        let mut queue = thread.queue.lock().unwrap();
        let kind = |target: &Target| matches!(target, Target::Background(_));
        // A menu to show goes first: waiting preparations would only delay
        // it. A newer preparation replaces a waiting one of its kind.
        if request.prepare {
            queue.retain(|waiting| !waiting.prepare || kind(&waiting.target) != kind(&request.target));
        } else {
            queue.retain(|waiting| !waiting.prepare);
        }
        queue.push_back(request);
    }
    unsafe {
        let _ = PostMessageW(Some(HWND(thread.hwnd as _)), WM_RUN, WPARAM(0), LPARAM(0));
    }
}

fn start() -> MenuThread {
    let (tx, rx) = std::sync::mpsc::channel::<isize>();
    let spawned = std::thread::Builder::new()
        .name("seek-shell-menu".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let instance = windows::Win32::Foundation::HINSTANCE(GetModuleHandleW(std::ptr::null()) as _);
            let class = w!("Seek.ShellMenuOwner");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wndproc),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!(""),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
            .unwrap_or_default();
            let _ = tx.send(hwnd.0 as isize);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    let hwnd = spawned.ok().and_then(|_| rx.recv().ok()).unwrap_or(0);
    MenuThread {
        hwnd,
        queue: Mutex::new(VecDeque::new()),
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_RUN || (msg == WM_TIMER && wp.0 == SETTLE_TIMER) {
        if msg == WM_TIMER {
            unsafe {
                let _ = KillTimer(Some(hwnd), SETTLE_TIMER);
            }
        }
        // Not `while let`: its scrutinee would keep the queue locked while
        // each menu runs; `let else` releases the lock before `run`.
        #[allow(clippy::while_let_loop)]
        loop {
            let next = THREAD.get().and_then(|t| {
                let mut queue = t.queue.lock().unwrap();
                // A show waits for nothing; a settling preparation waits its turn.
                let now = std::time::Instant::now();
                let ready = queue
                    .iter()
                    .position(|r| r.not_before.is_none_or(|at| at <= now));
                match ready {
                    Some(i) => queue.remove(i).map(Ok),
                    None => queue
                        .iter()
                        .filter_map(|r| r.not_before)
                        .min()
                        .map(|at| Err(at - now)),
                }
            });
            let request = match next {
                Some(Ok(request)) => request,
                Some(Err(wait)) => {
                    unsafe {
                        SetTimer(Some(hwnd), SETTLE_TIMER, wait.as_millis() as u32 + 1, None);
                    }
                    break;
                }
                None => break,
            };
            if let Err(error) = run(hwnd, request) {
                eprintln!("shell menu: {error}");
            }
        }
        return LRESULT(0);
    }
    if matches!(msg, WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR) {
        let handled = OPEN_MENU.with(|open| {
            let open = open.borrow();
            let (two, three) = open.as_ref()?;
            unsafe {
                if let Some(three) = three {
                    let mut result = LRESULT(0);
                    return three
                        .HandleMenuMsg2(msg, wp, lp, Some(&mut result))
                        .is_ok()
                        .then_some(result);
                }
                two.as_ref()?.HandleMenuMsg(msg, wp, lp).is_ok().then_some(LRESULT(0))
            }
        });
        if let Some(result) = handled {
            return result;
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

struct Pidl(*mut ITEMIDLIST);
impl Drop for Pidl {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CoTaskMemFree(Some(self.0 as *const _)) }
        }
    }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn parse(path: &Path) -> windows::core::Result<Pidl> {
    let name = wide(path);
    let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
    unsafe { SHParseDisplayName(PCWSTR(name.as_ptr()), None, &mut pidl, 0, None)? };
    Ok(Pidl(pidl))
}

/// The shell's menu object for `target`, and the folder commands run in.
fn context_menu(owner: HWND, target: &Target) -> windows::core::Result<(IContextMenu, Option<PathBuf>)> {
    unsafe {
        match target {
            Target::Background(folder) => {
                let pidl = parse(folder)?;
                let shell: IShellFolder = SHBindToObject(None, pidl.0, None)?;
                Ok((shell.CreateViewObject(owner)?, Some(folder.clone())))
            }
            Target::Items(items) => {
                let first = items.first().ok_or(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_INVALIDARG,
                ))?;
                let parent = first.parent().map(Path::to_path_buf);
                let pidls: Vec<Pidl> = items.iter().map(|p| parse(p)).collect::<Result<_, _>>()?;
                let same_folder = items.iter().all(|p| p.parent() == first.parent());
                if same_folder {
                    // Through the item's real parent in the shell namespace, so
                    // drive roots and the profile folder work too.
                    let mut last: *mut ITEMIDLIST = std::ptr::null_mut();
                    let shell: IShellFolder = SHBindToParent(pidls[0].0, Some(&mut last))?;
                    let children: Vec<*const ITEMIDLIST> = pidls
                        .iter()
                        .map(|p| ILFindLastID(p.0) as *const ITEMIDLIST)
                        .collect();
                    Ok((shell.GetUIObjectOf(owner, &children, None)?, parent))
                } else {
                    // Search results from several folders: through the desktop,
                    // with full ID lists, as Explorer's own search results.
                    let desktop = SHGetDesktopFolder()?;
                    let full: Vec<*const ITEMIDLIST> = pidls.iter().map(|p| p.0 as *const _).collect();
                    Ok((desktop.GetUIObjectOf(owner, &full, None)?, parent))
                }
            }
        }
    }
}

/// Builds the menu: the shell handlers fill the popup.
fn build(owner: HWND, target: &Target, extended: bool) -> windows::core::Result<Prepared> {
    let (menu, directory) = context_menu(owner, target)?;
    unsafe {
        let popup = CreatePopupMenu()?;
        let prepared = Prepared {
            target: target.clone(),
            extended,
            menu,
            popup,
            directory,
        };
        let mut flags = CMF_NORMAL | CMF_EXPLORE;
        if extended {
            flags |= CMF_EXTENDEDVERBS;
        }
        prepared.menu.QueryContextMenu(popup, 0, 1, 0x7FFF, flags).ok()?;
        Ok(prepared)
    }
}

fn run(host: HWND, request: Request) -> windows::core::Result<()> {
    let owner = if request.owner != 0 { HWND(request.owner as _) } else { host };
    let ready = PREPARED.with(|prepared| {
        let mut prepared = prepared.borrow_mut();
        prepared.retain(|(_, built)| built.elapsed() < FRESH);
        let i = prepared
            .iter()
            .position(|(p, _)| p.target.same(&request.target) && p.extended == request.extended)?;
        prepared.remove(i)
    });
    let (prepared, built) = match ready {
        Some(ready) => ready,
        None => (build(owner, &request.target, request.extended)?, std::time::Instant::now()),
    };
    if request.prepare {
        PREPARED.with(|slot| {
            let mut slot = slot.borrow_mut();
            slot.push_back((prepared, built));
            while slot.len() > KEEP {
                slot.pop_front();
            }
        });
        return Ok(());
    }
    let menu = prepared.menu.clone();
    let popup = prepared.popup;
    let directory = prepared.directory.clone();
    unsafe {
        OPEN_MENU.with(|open| *open.borrow_mut() = Some((menu.cast().ok(), menu.cast().ok())));
        theme_menus(host, DARK.load(std::sync::atomic::Ordering::Relaxed));
        // The host must be foreground, or the menu won't close on a click elsewhere.
        let _ = SetForegroundWindow(host);
        let (x, y) = request.point;
        let chosen = TrackPopupMenuEx(popup, (TPM_RETURNCMD | TPM_RIGHTBUTTON).0, x, y, host, None);
        let _ = PostMessageW(Some(host), WM_NULL, WPARAM(0), LPARAM(0));
        OPEN_MENU.with(|open| *open.borrow_mut() = None);
        let id = chosen.0 as u32;
        let result = if id == 0 {
            Ok(())
        } else {
            invoke(owner, &menu, directory.as_deref(), id - 1, (x, y))
        };
        // Destroys the popup.
        drop(prepared);
        // Back to Seek, which the menu took the focus from.
        if request.owner != 0 {
            let _ = SetForegroundWindow(owner);
        }
        result
    }
}

fn invoke(
    owner: HWND,
    menu: &IContextMenu,
    directory: Option<&Path>,
    offset: u32,
    (x, y): (i32, i32),
) -> windows::core::Result<()> {
    let directory = directory.map(wide);
    let info = CMINVOKECOMMANDINFOEX {
        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
        fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE,
        hwnd: owner,
        // MAKEINTRESOURCE(offset): the command by its position, not a verb name.
        lpVerb: PCSTR(offset as usize as *const u8),
        lpVerbW: PCWSTR(offset as usize as *const u16),
        lpDirectoryW: directory.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ptInvoke: POINT { x, y },
        ..Default::default()
    };
    unsafe { menu.InvokeCommand(&info as *const _ as *const CMINVOKECOMMANDINFO) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "timing probe: cargo test -p seek --bin seek shell_menu_timing -- --ignored --nocapture"]
    fn shell_menu_timing() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        }
        let home = std::env::var("USERPROFILE").unwrap();
        let downloads = PathBuf::from(&home).join("Downloads");
        let files: Vec<PathBuf> = std::fs::read_dir(&downloads).unwrap().flatten().map(|e| e.path()).take(4).collect();
        let mut targets = vec![Target::Background(downloads.clone())];
        targets.extend(files.iter().map(|f| Target::Items(vec![f.clone()])));
        targets.push(Target::Items(files.clone()));
        for round in 0..2 {
            for target in &targets {
                let t = std::time::Instant::now();
                let (menu, _) = context_menu(HWND::default(), target).unwrap();
                let made = t.elapsed();
                unsafe {
                    let popup = CreatePopupMenu().unwrap();
                    menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE).ok().unwrap();
                    let n = GetMenuItemCount(Some(popup));
                    println!("round {round} {:>5.0} ms (object {:>4.0} ms) {n} items: {}", t.elapsed().as_secs_f64()*1e3, made.as_secs_f64()*1e3, match target { Target::Background(_) => "background".into(), Target::Items(i) => format!("{} item(s) {:?}", i.len(), i[0].extension()) });
                    let _ = DestroyMenu(popup);
                }
            }
        }
    }
    #[test]
    fn builds_the_shell_menu_for_a_file_and_a_folder_background() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("note.txt");
        std::fs::write(&file, b"x").unwrap();
        for target in [Target::Items(vec![file.clone()]), Target::Background(dir.path().to_path_buf())] {
            let (menu, _) = context_menu(HWND::default(), &target).unwrap();
            unsafe {
                let popup = CreatePopupMenu().unwrap();
                menu.QueryContextMenu(popup, 0, 1, 0x7FFF, CMF_NORMAL | CMF_EXPLORE)
                    .ok()
                    .unwrap();
                assert!(GetMenuItemCount(Some(popup)) > 0);
                let _ = DestroyMenu(popup);
            }
        }
    }
}
