//! Seek: drops that carry no files on disk. Browsers drag pictures and links,
//! and Outlook its attachments and emails, as "virtual files": names in
//! `FileGroupDescriptorW`, contents in `FileContents` read on request. A bare
//! link comes as `UniformResourceLocatorW`. GPUI only understands paths, so
//! the names are given paths in a fresh staging folder when the drag enters,
//! and the contents are written there when it is dropped, before GPUI hears
//! of the drop. The app then copies them in like any dropped file.
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
};
use windows::{
    Win32::{
        Foundation::HGLOBAL,
        System::{
            Com::{
                IDataObject, IStream, DVASPECT_CONTENT, FORMATETC, STGM_CREATE, STGM_READWRITE,
                STGM_SHARE_EXCLUSIVE, STGMEDIUM, StructuredStorage::StgCreateDocfile, TYMED_HGLOBAL,
                TYMED_ISTORAGE, TYMED_ISTREAM,
            },
            DataExchange::RegisterClipboardFormatW,
            Memory::{GlobalLock, GlobalSize, GlobalUnlock},
            Ole::ReleaseStgMedium,
        },
        UI::Shell::{FILEDESCRIPTORW, FILEGROUPDESCRIPTORW},
    },
    core::{HSTRING, PCWSTR},
};

/// Most items one drop may carry; a descriptor claiming more is refused.
const MAX_ITEMS: usize = 1_000;
/// Most bytes one item may hold.
const MAX_BYTES: u64 = 4 << 30;
const FD_FILESIZE: u32 = 0x40;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;

enum Source {
    /// The `lindex` of its `FileContents`.
    Contents(i32),
    Bytes(Vec<u8>),
}

struct Item {
    /// Inside the staging folder; folders before what they hold.
    relative: PathBuf,
    folder: bool,
    size: Option<u64>,
    source: Source,
}

pub(crate) struct Pending {
    data: IDataObject,
    staging: PathBuf,
    items: Vec<Item>,
}

fn format(name: &str) -> u16 {
    unsafe { RegisterClipboardFormatW(PCWSTR(HSTRING::from(name).as_ptr())) as u16 }
}

fn formatetc(format: u16, index: i32, tymed: i32) -> FORMATETC {
    FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: index,
        tymed: tymed as u32,
    }
}

/// The bytes of an HGLOBAL medium, at most `limit`.
unsafe fn global_bytes(global: HGLOBAL, limit: Option<usize>) -> Vec<u8> {
    unsafe {
        let size = GlobalSize(global);
        let size = limit.map_or(size, |l| l.min(size));
        let pointer = GlobalLock(global) as *const u8;
        if pointer.is_null() {
            return vec![];
        }
        let bytes = std::slice::from_raw_parts(pointer, size).to_vec();
        let _ = GlobalUnlock(global);
        bytes
    }
}

/// A name from a descriptor made safe to use as a path inside the staging
/// folder: no drive, no `..`, no characters Windows refuses.
fn safe_relative(name: &str) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for part in name.split(['\\', '/']) {
        let cleaned: String = part
            .chars()
            .map(|c| if c < ' ' || "<>:\"|?*".contains(c) { '_' } else { c })
            .collect();
        let cleaned = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
        if cleaned.is_empty() || cleaned == "." || cleaned == ".." {
            continue;
        }
        out.push(cleaned);
    }
    (!out.as_os_str().is_empty()).then_some(out)
}

/// A link's file name: its page's host, as browsers name dropped links.
fn link_name(url: &str) -> String {
    let host = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .trim_start_matches("www.");
    let host = safe_relative(host)
        .and_then(|p| p.to_str().map(str::to_owned))
        .unwrap_or_else(|| "Link".into());
    format!("{host}.url")
}

fn shortcut(url: &str) -> Vec<u8> {
    format!("[InternetShortcut]\r\nURL={url}\r\n").into_bytes()
}

/// The virtual files `data` carries, if any; None when it holds real files
/// (handled as before) or nothing Seek can save.
pub(crate) fn read(data: &IDataObject) -> Option<Pending> {
    let items = descriptor_items(data).or_else(|| link_item(data))?;
    if items.is_empty() {
        return None;
    }
    Some(Pending {
        data: data.clone(),
        staging: staging_folder(),
        items,
    })
}

fn descriptor_items(data: &IDataObject) -> Option<Vec<Item>> {
    let request = formatetc(format("FileGroupDescriptorW"), -1, TYMED_HGLOBAL.0);
    unsafe {
        if data.QueryGetData(&request).is_err() {
            return None;
        }
        let mut medium = data.GetData(&request).ok()?;
        let bytes = global_bytes(medium.u.hGlobal, None);
        ReleaseStgMedium(&mut medium);
        let head = std::mem::size_of::<u32>();
        let one = std::mem::size_of::<FILEDESCRIPTORW>();
        let count = u32::from_ne_bytes(bytes.get(..head)?.try_into().ok()?) as usize;
        if count == 0 || count > MAX_ITEMS {
            return None;
        }
        // The descriptors follow the count; FILEGROUPDESCRIPTORW's layout
        // gives where the first one starts.
        let first = std::mem::offset_of!(FILEGROUPDESCRIPTORW, fgd);
        let mut items = Vec::new();
        let mut taken: Vec<PathBuf> = Vec::new();
        for index in 0..count {
            let at = first + index * one;
            let slice = bytes.get(at..at + one)?;
            let descriptor: FILEDESCRIPTORW = std::ptr::read_unaligned(slice.as_ptr() as *const _);
            // The descriptor is packed: copy the name out before reading it.
            let file_name = descriptor.cFileName;
            let name_end = file_name.iter().position(|c| *c == 0).unwrap_or(260);
            let name = String::from_utf16_lossy(&file_name[..name_end]);
            let Some(mut relative) = safe_relative(&name) else { continue };
            // Two attachments of one name keep both.
            if relative.components().count() == 1 {
                let original = relative.clone();
                let mut n = 2;
                while taken.contains(&relative) {
                    let stem = original.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                    let ext = original.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
                    relative = PathBuf::from(format!("{stem} ({n}){ext}"));
                    n += 1;
                }
                taken.push(relative.clone());
            }
            let folder = descriptor.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0;
            let size = (descriptor.dwFlags & FD_FILESIZE != 0)
                .then(|| ((descriptor.nFileSizeHigh as u64) << 32) | descriptor.nFileSizeLow as u64);
            items.push(Item {
                relative,
                folder,
                size,
                source: Source::Contents(index as i32),
            });
        }
        Some(items)
    }
}

fn link_item(data: &IDataObject) -> Option<Vec<Item>> {
    let request = formatetc(format("UniformResourceLocatorW"), -1, TYMED_HGLOBAL.0);
    unsafe {
        if data.QueryGetData(&request).is_err() {
            return None;
        }
        let mut medium = data.GetData(&request).ok()?;
        let bytes = global_bytes(medium.u.hGlobal, Some(64 * 1024));
        ReleaseStgMedium(&mut medium);
        let wide: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_ne_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
        let url = String::from_utf16_lossy(&wide).trim().to_string();
        if url.is_empty() || url.contains(['\r', '\n']) {
            return None;
        }
        Some(vec![Item {
            relative: PathBuf::from(link_name(&url)),
            folder: false,
            size: None,
            source: Source::Bytes(shortcut(&url)),
        }])
    }
}

/// A new folder for one drop under %TEMP%\Seek drops; folders from earlier
/// days are cleared away.
fn staging_folder() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let root = std::env::temp_dir().join("Seek drops");
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > 24 * 3600);
            if old {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    root.join(format!("{}-{stamp}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)))
}

impl Pending {
    /// What GPUI is told is being dragged: each top-level item's path.
    pub(crate) fn paths(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = Vec::new();
        for item in &self.items {
            let Some(first) = item.relative.components().next() else { continue };
            let path = self.staging.join(first);
            if !out.contains(&path) {
                out.push(path);
            }
        }
        out
    }

    /// Writes every item into the staging folder. An item that can't be
    /// read is left out; the rest are still written.
    pub(crate) fn write(&self) {
        let contents = format("FileContents");
        let _ = std::fs::create_dir_all(&self.staging);
        for item in &self.items {
            let path = self.staging.join(&item.relative);
            if item.folder {
                let _ = std::fs::create_dir_all(&path);
                continue;
            }
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let result = match &item.source {
                Source::Bytes(bytes) => std::fs::write(&path, bytes).map_err(|e| e.to_string()),
                Source::Contents(index) => self.write_contents(contents, *index, item.size, &path),
            };
            if let Err(error) = result {
                log::warn!("Seek: dropped item {} not saved: {error}", item.relative.display());
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    fn write_contents(&self, format: u16, index: i32, size: Option<u64>, path: &Path) -> Result<(), String> {
        let request = formatetc(format, index, TYMED_HGLOBAL.0 | TYMED_ISTREAM.0 | TYMED_ISTORAGE.0);
        unsafe {
            let mut medium: STGMEDIUM = self.data.GetData(&request).map_err(|e| e.to_string())?;
            let result = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
                let limit = size.map(|s| s.min(MAX_BYTES) as usize);
                std::fs::write(path, global_bytes(medium.u.hGlobal, limit)).map_err(|e| e.to_string())
            } else if medium.tymed == TYMED_ISTREAM.0 as u32 {
                match medium.u.pstm.as_ref() {
                    Some(stream) => copy_stream(stream, size, path),
                    None => Err("empty stream".into()),
                }
            } else if medium.tymed == TYMED_ISTORAGE.0 as u32 {
                // An Outlook email: a compound file (.msg).
                match medium.u.pstg.as_ref() {
                    Some(source) => {
                        let wide = HSTRING::from(path.as_os_str());
                        StgCreateDocfile(
                            PCWSTR(wide.as_ptr()),
                            STGM_CREATE | STGM_READWRITE | STGM_SHARE_EXCLUSIVE,
                            None,
                        )
                        .and_then(|dest| {
                            source.CopyTo(None, None, &dest)?;
                            dest.Commit(windows::Win32::System::Com::STGC_DEFAULT.0 as u32)
                        })
                        .map_err(|e| e.to_string())
                    }
                    None => Err("empty storage".into()),
                }
            } else {
                Err(format!("unexpected medium {}", medium.tymed))
            };
            ReleaseStgMedium(&mut medium);
            result
        }
    }
}

fn copy_stream(stream: &IStream, size: Option<u64>, path: &Path) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let limit = size.unwrap_or(MAX_BYTES).min(MAX_BYTES);
    let mut written = 0u64;
    let mut buffer = vec![0u8; 256 * 1024];
    while written < limit {
        let want = (limit - written).min(buffer.len() as u64) as u32;
        let mut read = 0u32;
        let status = unsafe { stream.Read(buffer.as_mut_ptr() as *mut _, want, Some(&mut read)) };
        if status.is_err() {
            return Err(status.to_string());
        }
        if read == 0 {
            break;
        }
        file.write_all(&buffer[..read as usize]).map_err(|e| e.to_string())?;
        written += read as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dropped_names_stay_inside_the_staging_folder() {
        assert_eq!(safe_relative(r"..\..\Windows\evil.exe"), Some(PathBuf::from(r"Windows\evil.exe")));
        assert_eq!(safe_relative(r"C:\x\report.pdf"), Some(PathBuf::from(r"C_\x\report.pdf")));
        assert_eq!(safe_relative("a?b*.png"), Some(PathBuf::from("a_b_.png")));
        assert_eq!(safe_relative("name. "), Some(PathBuf::from("name")));
        assert_eq!(safe_relative(".."), None);
    }
    /// A data object like Outlook's: two attachments of one name and one
    /// folder entry, contents as HGLOBALs; then a link alone.
    #[test]
    fn virtual_files_are_written_where_gpui_was_told() {
        use windows::Win32::{
            Foundation::HGLOBAL,
            System::{
                Com::{STGMEDIUM, STGMEDIUM_0},
                Memory::{GMEM_MOVEABLE, GlobalAlloc},
                Ole::OleInitialize,
            },
            UI::Shell::SHCreateDataObject,
        };
        unsafe fn global(bytes: &[u8]) -> HGLOBAL {
            unsafe {
                let g = GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)).unwrap();
                let p = GlobalLock(g) as *mut u8;
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
                let _ = GlobalUnlock(g);
                g
            }
        }
        unsafe fn set(data: &IDataObject, format: u16, index: i32, bytes: &[u8]) {
            unsafe {
                let medium = STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: global(bytes) },
                    pUnkForRelease: std::mem::ManuallyDrop::new(None),
                };
                data.SetData(&formatetc(format, index, TYMED_HGLOBAL.0), &medium, true).unwrap();
            }
        }
        unsafe {
            let _ = OleInitialize(None);
            let data: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            let names = ["Invoice.pdf", "Invoice.pdf", r"..\escape.txt"];
            let mut group = vec![0u8; std::mem::offset_of!(FILEGROUPDESCRIPTORW, fgd)];
            group[..4].copy_from_slice(&(names.len() as u32).to_ne_bytes());
            for (i, name) in names.iter().enumerate() {
                let mut d: FILEDESCRIPTORW = std::mem::zeroed();
                let wide: Vec<u16> = name.encode_utf16().collect();
                let mut file_name = [0u16; 260];
                file_name[..wide.len()].copy_from_slice(&wide);
                d.cFileName = file_name;
                d.dwFlags = FD_FILESIZE;
                d.nFileSizeLow = 5 + i as u32;
                group.extend_from_slice(std::slice::from_raw_parts(
                    &d as *const _ as *const u8,
                    std::mem::size_of::<FILEDESCRIPTORW>(),
                ));
            }
            set(&data, format("FileGroupDescriptorW"), -1, &group);
            for i in 0..names.len() {
                set(&data, format("FileContents"), i as i32, format!("file{i}xyz").as_bytes());
            }
            let pending = read(&data).expect("virtual files are recognised");
            let paths = pending.paths();
            let names: Vec<_> = paths.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
            assert_eq!(names, ["Invoice.pdf", "Invoice (2).pdf", "escape.txt"]);
            pending.write();
            // The shell's data object keeps one FileContents whatever its
            // index (Outlook and browsers keep one per index), so each file
            // holds the last one, cut to its own descriptor's size.
            assert_eq!(std::fs::read(&paths[0]).unwrap(), b"file2");
            assert_eq!(std::fs::read(&paths[1]).unwrap(), b"file2x");
            assert_eq!(std::fs::read(&paths[2]).unwrap(), b"file2xy");
            assert!(paths.iter().all(|p| p.starts_with(std::env::temp_dir().join("Seek drops"))));
            let _ = std::fs::remove_dir_all(paths[0].parent().unwrap());

            let link: IDataObject = SHCreateDataObject(None, None, None).unwrap();
            let url: Vec<u8> = "https://www.example.org/a\0".encode_utf16().flat_map(|c| c.to_ne_bytes()).collect();
            set(&link, format("UniformResourceLocatorW"), -1, &url);
            let pending = read(&link).expect("a bare link is recognised");
            let paths = pending.paths();
            pending.write();
            assert!(paths[0].ends_with("example.org.url"));
            assert!(std::fs::read_to_string(&paths[0]).unwrap().contains("URL=https://www.example.org/a"));
            let _ = std::fs::remove_dir_all(paths[0].parent().unwrap());
        }
    }
    #[test]
    fn a_dropped_link_becomes_a_shortcut_named_for_its_site() {
        assert_eq!(link_name("https://www.example.com/page?x=1"), "example.com.url");
        assert_eq!(link_name("not a url"), "not a url.url");
        assert_eq!(
            String::from_utf8(shortcut("https://example.com/")).unwrap(),
            "[InternetShortcut]\r\nURL=https://example.com/\r\n"
        );
    }
}
