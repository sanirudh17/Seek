//! Which programs hold a file open, from the Windows Restart Manager, and
//! ending one of them on request. Nothing here runs unless asked: it backs
//! "What's using this?" and the offer made when a file operation fails.
use std::path::{Path, PathBuf};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_MORE_DATA, ERROR_SUCCESS, FILETIME},
    System::{
        RestartManager::{
            CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmCritical, RmEndSession, RmExplorer, RmGetList,
            RmRegisterResources, RmService, RmStartSession,
        },
        Threading::{
            GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
            QueryFullProcessImageNameW, TerminateProcess,
        },
    },
};

/// Most files inside chosen folders that are checked; a whole drive would
/// take minutes.
pub const MAX_FILES: usize = 2_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    App,
    /// A Windows service: stopped in Services, never ended from here.
    Service(String),
    /// Windows Explorer: ending it takes the taskbar with it.
    Explorer,
    /// Windows itself depends on it.
    Critical,
    /// This copy of Seek (a preview it holds).
    Seek,
}

#[derive(Clone, Debug)]
pub struct Locker {
    pub pid: u32,
    /// When the process started, so a later "End" never hits a new process
    /// that was given the same id.
    pub started: u64,
    pub name: String,
    /// The program's file, when Windows lets Seek read it.
    pub program: Option<PathBuf>,
    pub kind: Kind,
}

impl Locker {
    pub fn can_end(&self) -> bool {
        self.kind == Kind::App
    }
    pub fn note(&self) -> Option<String> {
        match &self.kind {
            Kind::App => None,
            Kind::Service(name) => Some(format!("Windows service {name}: stop it in Services")),
            Kind::Explorer => Some("Windows Explorer: close the window or preview showing it".into()),
            Kind::Critical => Some("Part of Windows: can't be ended".into()),
            Kind::Seek => Some("This window: close the preview to let go".into()),
        }
    }
}

/// The files to ask about: each chosen file, and the files inside each
/// chosen folder (links and junctions are not followed). True when the
/// folders hold more than [`MAX_FILES`].
pub fn files_of(paths: &[PathBuf]) -> (Vec<PathBuf>, bool) {
    let mut out = Vec::new();
    let mut stack = Vec::new();
    for path in paths {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() => stack.push(path.clone()),
            Ok(_) => out.push(path.clone()),
            Err(_) => {}
        }
    }
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                stack.push(entry.path());
            } else if kind.is_file() {
                if out.len() >= MAX_FILES {
                    return (out, true);
                }
                out.push(entry.path());
            }
        }
    }
    (out, false)
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn text(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|c| *c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn ticks(time: FILETIME) -> u64 {
    ((time.dwHighDateTime as u64) << 32) | time.dwLowDateTime as u64
}

/// The programs holding any of `files` open, one entry per process.
pub fn lockers(files: &[PathBuf]) -> Result<Vec<Locker>, String> {
    if files.is_empty() {
        return Ok(vec![]);
    }
    let mut session = 0u32;
    let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
    let status = unsafe { RmStartSession(&mut session, 0, key.as_mut_ptr()) };
    if status != ERROR_SUCCESS {
        return Err(format!("Windows couldn't check which programs use it (error {status})"));
    }
    struct Session(u32);
    impl Drop for Session {
        fn drop(&mut self) {
            unsafe { RmEndSession(self.0) };
        }
    }
    let session = Session(session);
    let names: Vec<Vec<u16>> = files.iter().map(|f| wide(f)).collect();
    // Registered in batches: one call with thousands of names is refused.
    for chunk in names.chunks(256) {
        let pointers: Vec<*const u16> = chunk.iter().map(|n| n.as_ptr()).collect();
        let status = unsafe {
            RmRegisterResources(
                session.0,
                pointers.len() as u32,
                pointers.as_ptr(),
                0,
                std::ptr::null(),
                0,
                std::ptr::null(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(format!("Windows couldn't check which programs use it (error {status})"));
        }
    }
    let mut infos: Vec<RM_PROCESS_INFO> = Vec::new();
    for _ in 0..4 {
        let mut needed = 0u32;
        let mut count = infos.capacity() as u32;
        let mut reasons = 0u32;
        let status = unsafe {
            RmGetList(
                session.0,
                &mut needed,
                &mut count,
                if infos.capacity() == 0 { std::ptr::null_mut() } else { infos.as_mut_ptr() },
                &mut reasons,
            )
        };
        if status == ERROR_SUCCESS {
            unsafe { infos.set_len(count as usize) };
            break;
        }
        if status != ERROR_MORE_DATA {
            return Err(format!("Windows couldn't check which programs use it (error {status})"));
        }
        // More started holding it between the two calls: ask again with room.
        infos = Vec::with_capacity(needed as usize + 4);
    }
    let me = std::process::id();
    let mut out: Vec<Locker> = Vec::new();
    for info in &infos {
        let pid = info.Process.dwProcessId;
        if out.iter().any(|l| l.pid == pid) {
            continue;
        }
        let service = text(&info.strServiceShortName);
        let kind = if pid == me {
            Kind::Seek
        } else if info.ApplicationType == RmCritical {
            Kind::Critical
        } else if info.ApplicationType == RmService || !service.is_empty() {
            Kind::Service(if service.is_empty() { text(&info.strAppName) } else { service })
        } else if info.ApplicationType == RmExplorer {
            Kind::Explorer
        } else {
            Kind::App
        };
        let program = program(pid);
        let mut name = text(&info.strAppName);
        if name.trim().is_empty() {
            name = program
                .as_ref()
                .and_then(|p| p.file_stem())
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| format!("Process {pid}"));
        }
        out.push(Locker {
            pid,
            started: ticks(info.Process.ProcessStartTime),
            name,
            program,
            kind,
        });
    }
    out.sort_by(|a, b| b.can_end().cmp(&a.can_end()).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

/// What a running program is called, by its id.
pub fn program_name(pid: u32) -> Option<String> {
    let path = program(pid)?;
    crate::about::program_title(&path).or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))
}

fn program(pid: u32) -> Option<PathBuf> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size);
        CloseHandle(process);
        (ok != 0).then(|| PathBuf::from(String::from_utf16_lossy(&buffer[..size as usize])))
    }
}

/// Ends `locker`'s process, but only if it is still the same process (its
/// id can be reused once it exits) and an ordinary app.
pub fn end(locker: &Locker) -> Result<(), String> {
    if !locker.can_end() {
        return Err(locker.note().unwrap_or_else(|| "This can't be ended from Seek".into()));
    }
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION, 0, locker.pid);
        if process.is_null() {
            let code = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            return Err(if code == 5 {
                format!("Windows won't let Seek end {}. It may be running as administrator.", locker.name)
            } else {
                format!("{} has already closed", locker.name)
            });
        }
        let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        let same = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user) != 0
            && ticks(created) == locker.started;
        let result = if !same {
            Err(format!("{} has already closed", locker.name))
        } else if TerminateProcess(process, 1) == 0 {
            Err(format!("Windows wouldn't end {}: {}", locker.name, std::io::Error::last_os_error()))
        } else {
            Ok(())
        };
        CloseHandle(process);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn a_file_held_open_names_its_process_and_a_closed_one_names_none() {
        let dir = std::env::temp_dir().join(format!("seek-unlock-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        let file = dir.join("inner").join("held.txt");
        let mut held = std::fs::File::create(&file).unwrap();
        held.write_all(b"x").unwrap();
        let (files, capped) = files_of(std::slice::from_ref(&dir));
        assert_eq!(files, vec![file.clone()]);
        assert!(!capped);
        let found = lockers(&files).unwrap();
        let me = found.iter().find(|l| l.pid == std::process::id()).expect("this test holds the file");
        assert_eq!(me.kind, Kind::Seek);
        assert!(!me.can_end(), "Seek never ends itself");
        assert!(end(me).is_err());
        drop(held);
        assert!(lockers(&files).unwrap().is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_reused_process_id_is_never_ended() {
        let stale = Locker {
            pid: std::process::id(),
            started: 1,
            name: "Old".into(),
            program: None,
            kind: Kind::App,
        };
        assert_eq!(end(&stale).unwrap_err(), "Old has already closed");
    }
}
