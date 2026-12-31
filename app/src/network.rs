//! What is on the network around this PC, found without being asked: the
//! computers Windows' own Network folder knows, the ones that announce shared
//! folders themselves (most NAS boxes, Macs and Linux PCs do, over mDNS),
//! shared folders this account has used, and this PC. Everything goes through
//! Windows' own services, so there is no firewall question.
use std::{
    collections::BTreeMap,
    net::{TcpStream, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};
use windows_sys::Win32::NetworkManagement::Dns::*;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
unsafe fn text(pointer: *const u16) -> String {
    if pointer.is_null() {
        return String::new();
    }
    let length = (0..).take_while(|i| unsafe { *pointer.add(*i) } != 0).count();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(pointer, length) })
}

/// `\\server` alone, as its name.
pub fn server_of(path: &Path) -> Option<String> {
    let text = path.to_string_lossy();
    let name = text.strip_prefix(r"\\")?.trim_end_matches('\\');
    (!name.is_empty() && name != "?" && name != "." && !name.contains('\\')).then(|| name.to_string())
}

/// The folder above, where a shared folder's is its computer.
pub fn above(path: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\").filter(|r| !r.starts_with('?') && !r.starts_with('.')) {
        let parts: Vec<&str> = rest.split('\\').filter(|s| !s.is_empty()).collect();
        // A Linux distribution has nothing above it to show.
        if parts.len() < 2 || (parts.len() == 2 && parts[0].to_lowercase().starts_with("wsl")) {
            return None;
        }
        return Some(PathBuf::from(format!(r"\\{}", parts[..parts.len() - 1].join(r"\"))));
    }
    path.parent().map(Path::to_path_buf)
}

/// The folders a computer shares, without the hidden ones (C$, print$).
pub fn shares(server: &str) -> Result<Vec<String>, String> {
    use windows_sys::Win32::{
        NetworkManagement::NetManagement::{MAX_PREFERRED_LENGTH, NetApiBufferFree},
        Storage::FileSystem::{NetShareEnum, SHARE_INFO_1, STYPE_DISKTREE},
    };
    let name = wide(&format!(r"\\{server}"));
    let (mut buffer, mut read, mut total) = (std::ptr::null_mut::<u8>(), 0, 0);
    let result = unsafe {
        NetShareEnum(name.as_ptr(), 1, &mut buffer, MAX_PREFERRED_LENGTH, &mut read, &mut total, std::ptr::null_mut())
    };
    if result != 0 {
        return Err(match result {
            5 | 1326 | 1327 | 1331 => format!("{server} asks you to sign in. Open it once in File Explorer to do that."),
            53 | 64 | 121 | 1231 | 1722 => format!("{server} can't be reached. Check that it is on and on this network."),
            code => std::io::Error::from_raw_os_error(code as i32).to_string(),
        });
    }
    let mut names = Vec::new();
    unsafe {
        for share in std::slice::from_raw_parts(buffer.cast::<SHARE_INFO_1>(), if buffer.is_null() { 0 } else { read as usize }) {
            let name = text(share.shi1_netname);
            if share.shi1_type == STYPE_DISKTREE && !name.ends_with('$') {
                names.push(name);
            }
        }
        NetApiBufferFree(buffer.cast());
    }
    names.sort_by_key(|name| name.to_lowercase());
    Ok(names)
}

/// Computers that announced shared folders, while a search runs.
static HEARD: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

unsafe extern "system" fn heard(status: u32, _: *const core::ffi::c_void, records: *const DNS_RECORDW) {
    if status != 0 || records.is_null() {
        return;
    }
    let (mut label, mut host) = (String::new(), String::new());
    let mut record = records;
    while !record.is_null() {
        let entry = unsafe { &*record };
        match entry.wType {
            // "Living room NAS._smb._tcp.local"
            DNS_TYPE_PTR => {
                let name = unsafe { text(entry.Data.PTR.pNameHost) };
                if let Some((instance, _)) = name.split_once("._smb._tcp") {
                    label = instance.to_string();
                }
            }
            DNS_TYPE_SRV => host = unsafe { text(entry.Data.SRV.pNameTarget) }.trim_end_matches('.').to_string(),
            _ => {}
        }
        record = entry.pNext;
    }
    unsafe { DnsFree(records.cast(), DnsFreeRecordList) };
    if label.is_empty() {
        return;
    }
    if host.is_empty() {
        host = format!("{}.local", label.replace(' ', "-"));
    }
    HEARD.lock().unwrap().insert(label, host);
}

/// Listens for announcements for `time`.
fn announced(time: Duration) -> Vec<(String, String)> {
    HEARD.lock().unwrap().clear();
    let name = wide("_smb._tcp.local");
    let request = DNS_SERVICE_BROWSE_REQUEST {
        Version: 1,
        InterfaceIndex: 0,
        QueryName: name.as_ptr(),
        Anonymous: DNS_SERVICE_BROWSE_REQUEST_0 { pBrowseCallback: Some(heard) },
        pQueryContext: std::ptr::null_mut(),
    };
    let mut cancel: DNS_SERVICE_CANCEL = unsafe { std::mem::zeroed() };
    // 9506: started, answers follow.
    if unsafe { DnsServiceBrowse(&request, &mut cancel) } == 9506 {
        std::thread::sleep(time);
        unsafe { DnsServiceBrowseCancel(&cancel) };
    }
    std::mem::take(&mut *HEARD.lock().unwrap()).into_iter().collect()
}

/// What Windows' Network folder lists. It can take many seconds.
fn windows_knows() -> windows::core::Result<Vec<(String, String)>> {
    use windows::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
        UI::Shell::{
            BHID_EnumItems, FOLDERID_NetworkFolder, IEnumShellItems, IShellItem, KF_FLAG_DEFAULT, SHGetKnownFolderItem,
            SIGDN, SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
        },
    };
    let mut found = Vec::new();
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let name = |item: &IShellItem, kind: SIGDN| {
            let raw = item.GetDisplayName(kind).ok()?;
            let name = raw.to_string().ok();
            CoTaskMemFree(Some(raw.0 as *const _));
            name
        };
        let mut look = || -> windows::core::Result<()> {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_NetworkFolder, KF_FLAG_DEFAULT, None)?;
            let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            loop {
                let mut next = [None];
                let _ = items.Next(&mut next, None);
                let [Some(item)] = &next else { return Ok(()) };
                // Routers, printers and TVs are listed too; only a computer
                // has an address of its own.
                let server = name(item, SIGDN_DESKTOPABSOLUTEPARSING).and_then(|p| server_of(Path::new(&p)));
                if let Some(server) = server {
                    let label = name(item, SIGDN_NORMALDISPLAY).unwrap_or_else(|| server.clone());
                    found.push((label, server));
                }
            }
        };
        let result = look();
        CoUninitialize();
        result?;
    }
    Ok(found)
}

/// Whether a computer used before answers now.
fn answers(server: &str) -> bool {
    (server, 445u16)
        .to_socket_addrs()
        .is_ok_and(|mut all| all.any(|address| TcpStream::connect_timeout(&address, Duration::from_millis(900)).is_ok()))
}

/// The name a computer is known by, however it was found.
fn key(server: &str) -> String {
    server.to_lowercase().trim_end_matches(".local").to_string()
}

/// This PC first, then the computers around it. Takes seconds: `more` is
/// called with the list each time it grows.
pub fn computers(used: Vec<String>, more: impl Fn(Vec<(String, PathBuf)>)) {
    let (send, receive) = mpsc::channel::<Vec<(String, String)>>();
    let own = std::env::var("COMPUTERNAME").unwrap_or_default();
    let mut list: Vec<(String, String)> = Vec::new();
    if !own.is_empty() {
        list.push((own.clone(), own));
    }
    let show = |list: &[(String, String)]| {
        more(list.iter().map(|(label, server)| (label.clone(), PathBuf::from(format!(r"\\{server}")))).collect());
    };
    show(&list);
    let looks: Vec<Box<dyn FnOnce() -> Vec<(String, String)> + Send>> = vec![
        Box::new(|| announced(Duration::from_secs(4))),
        Box::new(|| windows_knows().unwrap_or_default()),
        Box::new(move || used.into_iter().take(12).filter(|server| answers(server)).map(|s| (s.clone(), s)).collect()),
    ];
    for look in looks {
        let send = send.clone();
        std::thread::spawn(move || {
            let _ = send.send(look());
        });
    }
    drop(send);
    let end = Instant::now() + Duration::from_secs(30);
    while let Ok(found) = receive.recv_timeout(end.saturating_duration_since(Instant::now())) {
        let before = list.len();
        for (label, server) in found {
            if !list.iter().any(|(_, known)| key(known) == key(&server)) {
                list.push((label, server));
            }
        }
        if list.len() != before {
            list[1..].sort_by_key(|(label, _)| label.to_lowercase());
            show(&list);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{above, computers, key, server_of, shares};
    use std::path::{Path, PathBuf};
    #[test]
    fn a_shared_folder_sits_in_its_computer() {
        assert_eq!(server_of(Path::new(r"\\NAS")).as_deref(), Some("NAS"));
        assert_eq!(server_of(Path::new(r"\\NAS\photos")), None);
        assert_eq!(server_of(Path::new(r"\\?\C:\x")), None);
        assert_eq!(above(Path::new(r"\\NAS\photos\2026")), Some(PathBuf::from(r"\\NAS\photos")));
        assert_eq!(above(Path::new(r"\\NAS\photos")), Some(PathBuf::from(r"\\NAS")));
        assert_eq!(above(Path::new(r"\\NAS")), None);
        assert_eq!(above(Path::new(r"\\wsl.localhost\Ubuntu\")), None);
        assert_eq!(above(Path::new(r"C:\Users")), Some(PathBuf::from(r"C:\")));
        assert_eq!(key("NAS.local"), key("nas"));
    }
    /// The real network: prints counts only.
    #[test]
    #[ignore = "looks at the real network for a few seconds"]
    fn this_pc_is_found_and_lists_its_shares() {
        let started = std::time::Instant::now();
        let last = std::sync::Mutex::new(vec![]);
        computers(vec![], |list| {
            println!("{} after {} ms", list.len(), started.elapsed().as_millis());
            *last.lock().unwrap() = list;
        });
        println!("done after {} ms", started.elapsed().as_millis());
        assert!(!last.lock().unwrap().is_empty());
        println!("shares here: {}", shares("localhost").unwrap().len());
        println!("{}", shares("no-such-computer-here").unwrap_err());
        let rows = crate::browse::read(Path::new(r"\\localhost\C$\Windows")).unwrap();
        assert!(rows.iter().any(|r| r.path == Path::new(r"\\localhost\C$\Windows\System32")), "{:?}", rows.first().map(|r| r.path.clone()));
    }
}
