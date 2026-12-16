//! Adapted from rustyfiles (MIT, Copyright (c) 2026 Özer Güzel (gelenmedya),
//! https://github.com/gelenmedya/rustyfiles, crates/rf-dialog at 0f6ab38ce7fd).
//! "Issue N" below refers to rustyfiles' issue tracker; see
//! licenses/reference-projects.txt.
//! Inside the calling app: hand the request to Seek and wait for the answer without
//! freezing the app (its messages keep being pumped while the user picks).

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HMODULE, HWND, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
use windows::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId};
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, ASFW_ANY, DispatchMessageW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE, PeekMessageW, PostQuitMessage, QS_ALLINPUT,
    TranslateMessage, WM_QUIT,
};
use windows::core::{HSTRING, PCWSTR};

use crate::proto::{Request, Response};

/// How long Seek may take to pick up the request (a cold start is well under a second).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// The folder this DLL was loaded from (seek.exe sits next to it).
fn own_dir() -> Option<PathBuf> {
    unsafe {
        let mut m = HMODULE::default();
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(own_dir as *const c_void as *const u16),
            &mut m,
        )
        .ok()?;
        let mut buf = vec![0u16; 32768];
        let n = GetModuleFileNameW(Some(m), &mut buf) as usize;
        if n == 0 {
            return None;
        }
        PathBuf::from(String::from_utf16_lossy(&buf[..n])).parent().map(|p| p.to_path_buf())
    }
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Waits for `event` while dispatching the thread's messages. `false` on timeout or WM_QUIT.
fn pump_until(event: HANDLE, timeout: Option<Duration>) -> bool {
    let start = Instant::now();
    loop {
        let left = timeout.map(|t| t.saturating_sub(start.elapsed()));
        if left == Some(Duration::ZERO) {
            return false;
        }
        let ms = left.map_or(u32::MAX, |l| l.as_millis().min(u32::MAX as u128 - 1) as u32);
        let r = unsafe { MsgWaitForMultipleObjectsEx(Some(&[event]), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        if r == WAIT_OBJECT_0 {
            return true;
        }
        if r.0 == WAIT_OBJECT_0.0 + 1 {
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_QUIT {
                        // the app is quitting: give the message back and stop waiting
                        PostQuitMessage(msg.wParam.0 as i32);
                        return false;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            continue;
        }
        return false; // timeout or failure
    }
}

/// Takes back an overlapped operation on `pipe` that is still running, and waits until the system is done with `ov` (and with the
/// buffer it was given). Call it before `ov` or its buffer goes out of scope with the operation unfinished.
///
/// WHY (rustyfiles issue 1126, a private review: "on ConnectNamedPipe timeout or WM_QUIT, pick()/io() return without calling CancelIoEx +
/// GetOverlappedResult(..., true)"). A pending read, write or connect keeps the addresses it was given; returning from the
/// function that owns them on a timeout or on the app's WM_QUIT left the kernel free to write into a stack that was already reused,
/// inside the app that asked for the dialog. Cancelled and waited for, nothing is written after the return.
fn abandon(pipe: HANDLE, ov: &OVERLAPPED) {
    let mut n = 0u32;
    // SAFETY: `ov` is the OVERLAPPED of the operation started on `pipe`; both outlive these two calls, and the wait returns only once
    // the system no longer uses them
    unsafe {
        let _ = CancelIoEx(pipe, Some(ov));
        let _ = GetOverlappedResult(pipe, ov, &mut n, true);
    }
}

/// Overlapped read/write of exactly `buf.len()` bytes, pumping messages meanwhile.
fn io(pipe: HANDLE, event: HANDLE, buf: &mut [u8], write: bool) -> bool {
    let mut done = 0usize;
    while done < buf.len() {
        let mut ov = OVERLAPPED { hEvent: event, ..Default::default() };
        let mut n = 0u32;
        let r = unsafe {
            if write {
                WriteFile(pipe, Some(&buf[done..]), Some(&mut n), Some(&mut ov))
            } else {
                ReadFile(pipe, Some(&mut buf[done..]), Some(&mut n), Some(&mut ov))
            }
        };
        match r {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if !pump_until(event, None) {
                    // (the app is quitting, or the wait failed: the read or write still holds `ov` and `buf`, see `abandon`)
                    abandon(pipe, &ov);
                    return false;
                }
                if unsafe { GetOverlappedResult(pipe, &ov, &mut n, false) }.is_err() {
                    return false;
                }
            }
            Err(_) => return false,
        }
        if n == 0 {
            return false;
        }
        done += n as usize;
    }
    true
}

/// 128 bits no other program can guess, for the pipe's name (a private security report: a name of the app's process id and a counter
/// could be guessed, and another program connected first to hand the app a forged answer).
fn unguessable() -> String {
    use std::hash::{BuildHasher, Hasher};
    let half = |salt: u64| {
        // (each RandomState has keys of its own, drawn from the system's random source)
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(salt);
        h.write_u128(Instant::now().elapsed().as_nanos());
        h.finish()
    };
    format!("{:016x}{:016x}", half(1), half(2))
}

/// The image of the process at the other end of `pipe`, when it can be asked.
fn client_image(pipe: HANDLE) -> Option<PathBuf> {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW};
    let mut pid = 0u32;
    unsafe { GetNamedPipeClientProcessId(pipe, &mut pid) }.ok()?;
    let h = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?);
    let mut buf = vec![0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe { QueryFullProcessImageNameW(h.0, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len) }.ok()?;
    Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
}

/// Whether two paths name one file. Each is resolved first: Windows gives the client's image with every junction resolved, while the
/// sidecar file keeps the path Seek was started from, and a Scoop install starts it through `scoop\apps\Seek\current`, a
/// junction to the version's folder, so the two spellings never matched and every app got Windows' own dialog (rustyfiles issue 2173).
fn same_file(a: &std::path::Path, b: &std::path::Path) -> bool {
    let plain = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().trim_start_matches(r"\\?\").to_string();
    plain(a).eq_ignore_ascii_case(&plain(b))
}

/// Asks Seek. `None`: it couldn't be reached or broke off (the caller shows Windows'
/// own dialog instead).
pub fn pick(req: &Request, owner: HWND) -> Option<Response> {
    static N: AtomicU32 = AtomicU32::new(0);
    let name = format!(r"\\.\pipe\seek-pick-{}-{}-{}", unsafe { GetCurrentProcessId() }, N.fetch_add(1, Ordering::Relaxed), unguessable());
    // next to the DLL (a dev build), or where the sidecar file says (the registered copy)
    let dir = own_dir()?;
    let exe = Some(dir.join("seek.exe"))
        .filter(|p| p.exists())
        .or_else(|| std::fs::read_to_string(dir.join("seek-exe.txt")).ok().map(|s| PathBuf::from(s.trim())).filter(|p| p.exists()));
    let Some(exe) = exe else {
        crate::log(&format!("pick: no seek.exe found from {}", dir.display()));
        return None;
    };
    unsafe {
        let pipe = Handle(
            // (the first and only instance of the name, and not from another PC)
            CreateNamedPipeW(
                &HSTRING::from(name.as_str()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 << 10,
                64 << 10,
                0,
                None,
            ),
        );
        if pipe.0.is_invalid() {
            return None;
        }
        let event = Handle(CreateEventW(None, true, false, None).ok()?);
        // Seek' window has to come to the front over this app
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let mut command = std::process::Command::new(&exe);
        command.args(["--pick", &name]);
        // (a test profile: Seek's own tests never touch the user's)
        if let Some(data) = std::env::var_os("SEEK_PICK_DATA") {
            command.arg("--data").arg(data);
        }
        if let Err(e) = command.spawn() {
            crate::log(&format!("pick: can't start {}: {e}", exe.display()));
            return None;
        }

        let mut ov = OVERLAPPED { hEvent: event.0, ..Default::default() };
        match ConnectNamedPipe(pipe.0, Some(&mut ov)) {
            Ok(()) => {}
            Err(e) if e.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
            Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                if !pump_until(event.0, Some(CONNECT_TIMEOUT)) {
                    crate::log("pick: Seek didn't connect");
                    // (the connect still holds `ov` on this stack, see `abandon`)
                    abandon(pipe.0, &ov);
                    return None;
                }
            }
            Err(_) => return None,
        }
        let _ = owner;
        // only Seek itself may answer (a private security report: another program that connected first could hand the app a
        // forged answer)
        match client_image(pipe.0) {
            Some(img) if same_file(&img, &exe) => {}
            other => {
                crate::log(&format!("pick: the pipe's other end is not Seek ({:?}); Windows' dialog instead", other));
                return None;
            }
        }
        let mut out = Vec::new();
        crate::proto::write_msg(&mut out, req).ok()?;
        if !io(pipe.0, event.0, &mut out, true) {
            return None;
        }
        let mut len = [0u8; 4];
        if !io(pipe.0, event.0, &mut len, false) {
            crate::log("pick: the answer didn't arrive (pipe closed)");
            return None;
        }
        let mut body = vec![0u8; u32::from_le_bytes(len).min(16 << 20) as usize];
        crate::log(&format!("pick: answer of {} bytes", body.len()));
        if !io(pipe.0, event.0, &mut body, false) {
            return None;
        }
        serde_json::from_slice(&body).ok()
    }
}

#[cfg(test)]
mod tests {
    /// The same file through a junction (as Scoop's `current` folder is) is the same file; another file is not.
    #[test]
    fn a_path_through_a_junction_names_the_same_file() {
        let root = std::env::temp_dir().join(format!("seek-dialog-junction-{}", std::process::id()));
        let real = root.join("1.2.1");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("seek.exe"), b"x").unwrap();
        std::fs::write(real.join("other.exe"), b"y").unwrap();
        let link = root.join("current");
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&real).output().is_ok_and(|o| o.status.success());
        if made {
            assert!(super::same_file(&real.join("seek.exe"), &link.join("seek.exe")));
            assert!(!super::same_file(&real.join("other.exe"), &link.join("seek.exe")));
        }
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
        assert!(super::same_file(std::path::Path::new(r"C:\Windows\notepad.exe"), std::path::Path::new(r"\\?\c:\windows\NOTEPAD.EXE")));
    }
}
