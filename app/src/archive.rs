//! ZIP archives (Phase 8.6): browse read-only like a folder, extract, and
//! compress. Archive contents are untrusted: names that escape the
//! destination (traversal, absolute paths, drive prefixes) are skipped, links
//! are never written or followed, sizes and counts are capped, and output is
//! created new, so nothing existing is ever replaced.
use seek_engine::{Found, walk};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

/// Most entries an archive may list or extract.
pub const MAX_ENTRIES: usize = 100_000;
/// Most bytes one extraction may write.
pub const MAX_BYTES: u64 = 8 << 30;

fn is_zip(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

/// `C:\a\b.zip\c\d` → (`C:\a\b.zip`, `c/d`). `None` when no ancestor is a
/// ZIP file. The archive itself gives an empty inner path.
pub fn split(path: &Path) -> Option<(PathBuf, String)> {
    let mut archive = PathBuf::new();
    let mut inner: Vec<String> = vec![];
    let mut found = false;
    for component in path.components() {
        if found {
            inner.push(component.as_os_str().to_string_lossy().into_owned());
            continue;
        }
        archive.push(component);
        if is_zip(&archive) && std::fs::metadata(&archive).is_ok_and(|m| m.is_file()) {
            found = true;
        }
    }
    found.then(|| (archive, inner.join("/")))
}

/// Inside an archive (not the archive file itself): read-only.
pub fn inside(path: &Path) -> bool {
    split(path).is_some_and(|(_, inner)| !inner.is_empty())
}

fn open(zip: &Path) -> Result<zip::ZipArchive<std::fs::File>, String> {
    let file = std::fs::File::open(zip).map_err(|e| e.to_string())?;
    let archive = zip::ZipArchive::new(file).map_err(|_| "This ZIP file can't be read".to_string())?;
    if archive.len() > MAX_ENTRIES {
        return Err(format!(
            "This ZIP file lists more than {MAX_ENTRIES} items"
        ));
    }
    Ok(archive)
}

fn unix_time(date: Option<zip::DateTime>) -> u32 {
    date.and_then(|d| {
        chrono::NaiveDate::from_ymd_opt(d.year() as i32, d.month() as u32, d.day() as u32)?
            .and_hms_opt(d.hour() as u32, d.minute() as u32, d.second() as u32)
    })
    .map_or(0, |t| t.and_utc().timestamp().clamp(0, u32::MAX as i64) as u32)
}

/// A safe relative name, with `/` separators, or `None` for names that would
/// escape (`..`, absolute, drive letters) or are empty.
fn safe_name(raw: &str) -> Option<String> {
    let raw = raw.replace('\\', "/");
    if raw.starts_with('/') || raw.contains(':') {
        return None;
    }
    let mut parts = vec![];
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            part => {
                if !crate::file_ops::valid_name(part) {
                    return None;
                }
                parts.push(part)
            }
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn is_link(entry: &zip::read::ZipFile<'_>) -> bool {
    entry.unix_mode().is_some_and(|mode| mode & 0o170000 == 0o120000)
}

/// What a ZIP file holds, for its preview.
pub fn contents(zip: &Path) -> Result<crate::document_preview::Listing, String> {
    use crate::document_preview::{Listed, Listing};
    let mut archive = open(zip)?;
    let mut listing = Listing::default();
    let mut top = std::collections::HashMap::<String, Listed>::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(|e| e.to_string())?;
        let Some(name) = safe_name(entry.name()) else { continue };
        let (first, deeper) = match name.split_once('/') {
            Some((first, _)) => (first, true),
            None => (name.as_str(), entry.is_dir()),
        };
        let file = !entry.is_dir();
        if file {
            listing.files += 1;
            listing.bytes = listing.bytes.saturating_add(entry.size());
        }
        let row = top.entry(first.to_lowercase()).or_insert_with(|| Listed {
            name: first.to_string(),
            folder: deeper,
            files: 0,
            bytes: 0,
        });
        row.folder |= deeper;
        row.files += usize::from(file);
        row.bytes = row.bytes.saturating_add(if file { entry.size() } else { 0 });
    }
    let mut entries: Vec<Listed> = top.into_values().collect();
    entries.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase()));
    listing.more = entries.len().saturating_sub(MAX_LISTED);
    entries.truncate(MAX_LISTED);
    listing.entries = entries;
    Ok(listing)
}
/// Rows a ZIP file's preview shows.
const MAX_LISTED: usize = 200;

/// The children of `inner` inside the archive, as rows for a folder view.
pub fn list(zip: &Path, inner: &str) -> Result<Vec<Found>, String> {
    let mut archive = open(zip)?;
    let prefix = if inner.is_empty() {
        String::new()
    } else {
        format!("{inner}/")
    };
    let mut seen = std::collections::HashMap::<String, Found>::new();
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).map_err(|e| e.to_string())?;
        let Some(name) = safe_name(entry.name()) else {
            continue;
        };
        let Some(rest) = name.strip_prefix(&prefix) else {
            continue;
        };
        let (child, deeper) = match rest.split_once('/') {
            Some((child, _)) => (child, true),
            None => (rest, entry.is_dir()),
        };
        if child.is_empty() || (!deeper && is_link(&entry)) {
            continue;
        }
        let key = child.to_lowercase();
        let path = zip.join(inner.replace('/', "\\")).join(child);
        let row = Found {
            path,
            kind: if deeper { walk::KIND_DIR } else { walk::KIND_FILE },
            size: if deeper { 0 } else { entry.size() },
            mtime: unix_time(entry.last_modified()),
            score: 0,
        };
        seen.entry(key).or_insert(row);
    }
    if !inner.is_empty() && seen.is_empty() {
        return Err("This folder isn't in the ZIP file".into());
    }
    Ok(seen.into_values().collect())
}

/// `name`, `name 2`, `name 3`… in `folder`, whichever is free.
fn free(folder: &Path, stem: &str, extension: &str) -> PathBuf {
    (1..10_000)
        .map(|n| {
            let name = if n == 1 {
                format!("{stem}{extension}")
            } else {
                format!("{stem} {n}{extension}")
            };
            folder.join(name)
        })
        .find(|path| std::fs::symlink_metadata(path).is_err())
        .unwrap_or_else(|| folder.join(format!("{stem} copy{extension}")))
}

fn copy_limited(
    from: &mut impl Read,
    to: &mut impl Write,
    limit: u64,
    cancel: &AtomicBool,
) -> Result<u64, String> {
    let mut buffer = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        let n = from.read(&mut buffer).map_err(|_| "The archive is damaged".to_string())?;
        if n == 0 {
            return Ok(total);
        }
        total += n as u64;
        if total > limit {
            return Err("The archive unpacks to more than the size limit".into());
        }
        to.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
    }
}

#[derive(Debug, Default)]
pub struct Extracted {
    pub folder: PathBuf,
    pub files: usize,
    /// Entries left out: unsafe names or links.
    pub skipped: usize,
}

/// Extracts the whole archive into a new folder beside it (named after the
/// archive, numbered if taken). On failure the partial folder stays, named,
/// so nothing is lost silently; the caller reports it.
fn extract_zip(zip: &Path, cancel: &AtomicBool) -> Result<Extracted, String> {
    let mut archive = open(zip)?;
    let declared: u64 = (0..archive.len())
        .filter_map(|i| archive.by_index_raw(i).ok().map(|e| e.size()))
        .sum();
    if declared > MAX_BYTES {
        return Err("This ZIP file unpacks to more than 8 GB".into());
    }
    let parent = zip.parent().ok_or("No folder for the extracted files")?;
    let stem = zip
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Archive".into());
    let folder = free(parent, &stem, "");
    std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
    let mut done = Extracted {
        folder: folder.clone(),
        ..Default::default()
    };
    let mut budget = MAX_BYTES;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|_| "The ZIP file is damaged".to_string())?;
        let Some(name) = safe_name(entry.name()) else {
            done.skipped += 1;
            continue;
        };
        if is_link(&entry) {
            done.skipped += 1;
            continue;
        }
        let target = folder.join(name.replace('/', "\\"));
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        // Every directory on the way was made by this extraction, inside the
        // new folder; create_new refuses anything already there.
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                done.skipped += 1;
                continue;
            }
            Err(error) => return Err(error.to_string()),
        };
        let written = copy_limited(&mut entry, &mut file, budget, cancel);
        match written {
            Ok(n) => budget -= n,
            Err(error) => {
                drop(file);
                let _ = std::fs::remove_file(&target);
                return Err(error);
            }
        }
        done.files += 1;
    }
    Ok(done)
}

/// Archive formats Seek can extract (browsing stays ZIP-only). The tar and 7z
/// readers follow rustyfiles' rf-archive (MIT) in which crates they use;
/// the safety rules are Seek's own, shared with ZIP through `Sink`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Zip,
    SevenZip,
    Tar,
    TarGz,
    TarBz2,
}

/// The format and the name stem (`photos.tar.gz` → `photos`).
pub fn format(path: &Path) -> Option<(Format, String)> {
    let name = path.file_name()?.to_string_lossy().into_owned();
    let lower = name.to_lowercase();
    let cut = |n: usize| name[..name.len() - n].to_string();
    let found = [
        (".tar.gz", Format::TarGz),
        (".tgz", Format::TarGz),
        (".tar.bz2", Format::TarBz2),
        (".tbz2", Format::TarBz2),
        (".tbz", Format::TarBz2),
        (".tar", Format::Tar),
        (".7z", Format::SevenZip),
        (".zip", Format::Zip),
    ]
    .into_iter()
    .find(|(ext, _)| lower.ends_with(ext) && lower.len() > ext.len())?;
    Some((found.1, cut(found.0.len())))
}

pub fn extractable(path: &Path) -> bool {
    format(path).is_some()
}

/// Where extracted entries go: one new folder, every rule checked per entry.
struct Sink<'a> {
    folder: PathBuf,
    budget: u64,
    entries: usize,
    done: Extracted,
    cancel: &'a AtomicBool,
}

impl<'a> Sink<'a> {
    fn new(archive: &Path, stem: &str, cancel: &'a AtomicBool) -> Result<Self, String> {
        let parent = archive.parent().ok_or("No folder for the extracted files")?;
        let folder = free(parent, if stem.is_empty() { "Archive" } else { stem }, "");
        std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
        Ok(Self {
            folder: folder.clone(),
            budget: MAX_BYTES,
            entries: 0,
            done: Extracted {
                folder,
                ..Default::default()
            },
            cancel,
        })
    }
    fn count(&mut self) -> Result<(), String> {
        self.entries += 1;
        if self.entries > MAX_ENTRIES {
            return Err("The archive has more than 100,000 entries".into());
        }
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Stopped".into());
        }
        Ok(())
    }
    fn skip(&mut self) -> Result<(), String> {
        self.count()?;
        self.done.skipped += 1;
        Ok(())
    }
    fn dir(&mut self, raw: &str) -> Result<(), String> {
        self.count()?;
        match safe_name(raw) {
            Some(name) => std::fs::create_dir_all(self.folder.join(name.replace('/', "\\")))
                .map_err(|e| e.to_string()),
            None => {
                self.done.skipped += 1;
                Ok(())
            }
        }
    }
    fn file(&mut self, raw: &str, from: &mut dyn Read) -> Result<(), String> {
        self.count()?;
        let Some(name) = safe_name(raw) else {
            self.done.skipped += 1;
            return Ok(());
        };
        let target = self.folder.join(name.replace('/', "\\"));
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
        {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                self.done.skipped += 1;
                return Ok(());
            }
            Err(error) => return Err(error.to_string()),
        };
        let mut from = from;
        match copy_limited(&mut from, &mut file, self.budget, self.cancel) {
            Ok(n) => {
                self.budget -= n;
                self.done.files += 1;
                Ok(())
            }
            Err(error) => {
                drop(file);
                let _ = std::fs::remove_file(&target);
                Err(error)
            }
        }
    }
}

/// Extracts any supported archive into a new folder beside it.
pub fn extract(path: &Path, cancel: &AtomicBool) -> Result<Extracted, String> {
    let (format, stem) = format(path).ok_or("Seek can't extract this kind of archive")?;
    match format {
        Format::Zip => extract_zip(path, cancel),
        Format::SevenZip => extract_7z(path, &stem, cancel),
        Format::Tar | Format::TarGz | Format::TarBz2 => {
            let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
            let file = std::io::BufReader::new(file);
            let reader: Box<dyn Read> = match format {
                Format::TarGz => Box::new(flate2::read::MultiGzDecoder::new(file)),
                Format::TarBz2 => Box::new(bzip2::read::MultiBzDecoder::new(file)),
                _ => Box::new(file),
            };
            extract_tar(reader, path, &stem, cancel)
        }
    }
}

fn extract_tar(
    reader: Box<dyn Read>,
    path: &Path,
    stem: &str,
    cancel: &AtomicBool,
) -> Result<Extracted, String> {
    let damaged = |_| "The archive is damaged".to_string();
    let mut archive = tar::Archive::new(reader);
    let mut sink = Sink::new(path, stem, cancel)?;
    for entry in archive.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let name = String::from_utf8_lossy(&entry.path_bytes()).into_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() {
            sink.dir(&name)?;
        } else if kind.is_file() || kind == tar::EntryType::Continuous {
            if entry.header().size().unwrap_or(0) > sink.budget {
                return Err("The archive unpacks to more than 8 GB".into());
            }
            sink.file(&name, &mut entry)?;
        } else if matches!(
            kind,
            tar::EntryType::XGlobalHeader | tar::EntryType::XHeader | tar::EntryType::GNULongName
                | tar::EntryType::GNULongLink
        ) {
            // Metadata the reader has already applied.
        } else {
            // Links, devices and FIFOs are never written.
            sink.skip()?;
        }
    }
    Ok(sink.done)
}

fn extract_7z(path: &Path, stem: &str, cancel: &AtomicBool) -> Result<Extracted, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut archive = sevenz_rust2::ArchiveReader::new(file, sevenz_rust2::Password::empty())
        .map_err(|error| match error {
            sevenz_rust2::Error::PasswordRequired | sevenz_rust2::Error::MaybeBadPassword(_) => {
                "This 7z file is password protected".to_string()
            }
            _ => "The 7z file is damaged".to_string(),
        })?;
    let declared: u64 = archive.archive().files.iter().map(|f| f.size()).sum();
    if declared > MAX_BYTES {
        return Err("This 7z file unpacks to more than 8 GB".into());
    }
    if archive.archive().files.len() > MAX_ENTRIES {
        return Err("The archive has more than 100,000 entries".into());
    }
    let mut sink = Sink::new(path, stem, cancel)?;
    let mut failure = None;
    let walked = archive.for_each_entries(|entry, reader| {
        let step = if entry.is_anti_item() {
            Ok(())
        } else if entry.is_directory() {
            sink.dir(entry.name())
        } else if is_7z_link(entry.windows_attributes()) {
            sink.skip()
        } else {
            sink.file(entry.name(), reader)
        };
        match step {
            Ok(()) => Ok(true),
            Err(error) => {
                failure = Some(error);
                Ok(false)
            }
        }
    });
    if let Some(error) = failure {
        return Err(error);
    }
    walked.map_err(|_| "The 7z file is damaged".to_string())?;
    Ok(sink.done)
}

/// 7z keeps Windows attributes, and POSIX modes in the high 16 bits when
/// bit 15 is set: either way, a link is never written.
fn is_7z_link(attributes: u32) -> bool {
    const REPARSE_POINT: u32 = 0x400;
    const UNIX_EXTENSION: u32 = 0x8000;
    attributes & REPARSE_POINT != 0
        || (attributes & UNIX_EXTENSION != 0 && (attributes >> 16) & 0o170000 == 0o120000)
}

/// Extracts one file to a private temporary folder, for opening it.
pub fn extract_one(path: &Path) -> Result<PathBuf, String> {
    let (zip, inner) = split(path).ok_or("Not inside a ZIP file")?;
    let mut archive = open(&zip)?;
    let index = (0..archive.len())
        .find(|i| {
            archive
                .by_index_raw(*i)
                .ok()
                .and_then(|e| safe_name(e.name()))
                .is_some_and(|name| name.eq_ignore_ascii_case(&inner))
        })
        .ok_or("This file isn't in the ZIP file")?;
    let mut entry = archive.by_index(index).map_err(|_| "The ZIP file is damaged".to_string())?;
    if is_link(&entry) {
        return Err("Links inside ZIP files are not opened".into());
    }
    use std::hash::{Hash, Hasher};
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    zip.hash(&mut hash);
    let folder = std::env::temp_dir()
        .join("Seek")
        .join("archive-open")
        .join(format!("{:016x}", hash.finish()));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let name = inner.rsplit('/').next().unwrap_or(&inner);
    let target = folder.join(name);
    let mut file = std::fs::File::create(&target).map_err(|e| e.to_string())?;
    copy_limited(&mut entry, &mut file, MAX_BYTES, &AtomicBool::new(false))?;
    Ok(target)
}

fn is_reparse(metadata: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    metadata.file_attributes() & 0x400 != 0 || metadata.file_type().is_symlink()
}

/// Compresses `paths` (from one folder) into a new ZIP beside them: the one
/// item's name, or "Archive" for several. Links and junctions are skipped,
/// never followed. A failed write removes the partial archive.
pub fn compress(paths: &[PathBuf], cancel: &AtomicBool) -> Result<(PathBuf, usize), String> {
    let first = paths.first().ok_or("Nothing to compress")?;
    let folder = first.parent().ok_or("No folder for the archive")?;
    let stem = if paths.len() == 1 {
        first
            .file_stem()
            .filter(|_| first.is_file())
            .or(first.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Archive".into())
    } else {
        "Archive".into()
    };
    let target = free(folder, &stem, ".zip");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .map_err(|e| e.to_string())?;
    let result = (|| {
        let mut writer = zip::ZipWriter::new(std::io::BufWriter::new(file));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        let mut stack: Vec<(PathBuf, String)> = paths
            .iter()
            .filter_map(|p| Some((p.clone(), p.file_name()?.to_string_lossy().into_owned())))
            .collect();
        let mut count = 0usize;
        while let Some((path, name)) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Stopped".to_string());
            }
            let Ok(metadata) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if is_reparse(&metadata) || path == target {
                continue;
            }
            count += 1;
            if count > MAX_ENTRIES {
                return Err(format!("More than {MAX_ENTRIES} items to compress"));
            }
            if metadata.is_dir() {
                writer
                    .add_directory(format!("{name}/"), options)
                    .map_err(|e| e.to_string())?;
                for child in std::fs::read_dir(&path).map_err(|e| e.to_string())?.flatten() {
                    let child_name = child.file_name().to_string_lossy().into_owned();
                    stack.push((child.path(), format!("{name}/{child_name}")));
                }
            } else {
                writer.start_file(&name, options).map_err(|e| e.to_string())?;
                let mut source = std::fs::File::open(&path).map_err(|e| e.to_string())?;
                copy_limited(&mut source, &mut writer, u64::MAX, cancel)?;
            }
        }
        writer
            .finish()
            .map_err(|e| e.to_string())?
            .flush()
            .map_err(|e| e.to_string())?;
        Ok(count)
    })();
    match result {
        Ok(count) => Ok((target, count)),
        Err(error) => {
            let _ = std::fs::remove_file(&target);
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tar_bytes(entries: &[(&str, &[u8])], link: Option<(&str, &str)>) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (name, data) in entries {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_entry_type(tar::EntryType::Regular);
            // Raw names, so hostile ones reach the extractor unchanged.
            let raw = name.as_bytes();
            header.as_old_mut().name[..raw.len()].copy_from_slice(raw);
            header.set_cksum();
            builder.append(&header, *data).unwrap();
        }
        if let Some((name, target)) = link {
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(tar::EntryType::Symlink);
            header.set_size(0);
            builder.append_link(&mut header, name, target).unwrap();
        }
        builder.into_inner().unwrap()
    }

    #[test]
    fn tar_family_extracts_safely_into_a_new_folder() {
        let dir = tempfile::tempdir().unwrap();
        let entries: &[(&str, &[u8])] = &[
            ("docs/readme.txt", b"hello"),
            ("../escape.txt", b"bad"),
            ("top.bin", b"1234"),
        ];
        let plain = tar_bytes(entries, Some(("evil-link", "C:/Windows")));
        std::fs::write(dir.path().join("pack.tar"), &plain).unwrap();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(&plain).unwrap();
        std::fs::write(dir.path().join("pack2.tar.gz"), gz.finish().unwrap()).unwrap();
        let mut bz = bzip2::write::BzEncoder::new(Vec::new(), bzip2::Compression::fast());
        bz.write_all(&plain).unwrap();
        std::fs::write(dir.path().join("pack3.tbz2"), bz.finish().unwrap()).unwrap();
        for (file, stem) in [("pack.tar", "pack"), ("pack2.tar.gz", "pack2"), ("pack3.tbz2", "pack3")] {
            let path = dir.path().join(file);
            assert!(extractable(&path));
            let done = extract(&path, &AtomicBool::new(false)).unwrap();
            assert_eq!(done.folder, dir.path().join(stem), "{file}");
            assert_eq!(done.files, 2, "{file}");
            assert_eq!(done.skipped, 2, "{file}: the escape and the link");
            assert_eq!(std::fs::read(done.folder.join("docs").join("readme.txt")).unwrap(), b"hello");
            assert!(!dir.path().join("escape.txt").exists());
            assert!(!done.folder.join("evil-link").exists());
        }
        // A second extraction never touches the first: it gets "pack 2".
        let again = extract(&dir.path().join("pack.tar"), &AtomicBool::new(false)).unwrap();
        assert_eq!(again.folder, dir.path().join("pack 2"));
    }

    #[test]
    fn seven_zip_extracts_files_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("bundle.7z");
        let mut writer = sevenz_rust2::ArchiveWriter::create(&path).unwrap();
        writer
            .push_archive_entry::<&[u8]>(sevenz_rust2::ArchiveEntry::new_directory("inner"), None)
            .unwrap();
        writer
            .push_archive_entry(
                sevenz_rust2::ArchiveEntry::new_file("inner/note.txt"),
                Some(&b"seven"[..]),
            )
            .unwrap();
        writer.finish().unwrap();
        let done = extract(&path, &AtomicBool::new(false)).unwrap();
        assert_eq!(done.folder, dir.path().join("bundle"));
        assert_eq!(done.files, 1);
        assert_eq!(std::fs::read(done.folder.join("inner").join("note.txt")).unwrap(), b"seven");
        assert!(is_7z_link(0x8000 | (0o120777 << 16)));
        assert!(is_7z_link(0x400));
        assert!(!is_7z_link(0x20 | 0x8000 | (0o100644 << 16)));
    }

    #[test]
    fn formats_and_stems() {
        let f = |n: &str| format(Path::new(n));
        assert_eq!(f(r"C:\a\Photos.TAR.GZ"), Some((Format::TarGz, "Photos".into())));
        assert_eq!(f("x.tgz"), Some((Format::TarGz, "x".into())));
        assert_eq!(f("x.7z"), Some((Format::SevenZip, "x".into())));
        assert_eq!(f("x.zip"), Some((Format::Zip, "x".into())));
        assert_eq!(f("x.rar"), None);
        assert_eq!(f(".tar"), None);
    }

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let file = std::fs::File::create(path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        for (name, bytes) in entries {
            if name.ends_with('/') {
                writer
                    .add_directory(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
            } else {
                writer
                    .start_file(*name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(bytes).unwrap();
            }
        }
        writer.finish().unwrap();
    }

    #[test]
    fn archives_browse_like_folders() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("photos.zip");
        make_zip(
            &zip,
            &[("a.txt", b"one"), ("sub/b.txt", b"two"), ("sub/deep/c.txt", b"3"), ("empty/", b"")],
        );
        let (archive, inner) = split(&zip.join("sub").join("deep")).unwrap();
        assert_eq!((archive.as_path(), inner.as_str()), (zip.as_path(), "sub/deep"));
        assert!(inside(&zip.join("sub")));
        assert!(!inside(&zip));
        assert!(split(&dir.path().join("plain")).is_none());
        let mut root = list(&zip, "").unwrap();
        root.sort_by(|a, b| a.path.cmp(&b.path));
        let names: Vec<_> = root
            .iter()
            .map(|r| (r.path.file_name().unwrap().to_string_lossy().into_owned(), r.kind))
            .collect();
        assert_eq!(
            names,
            [
                ("a.txt".into(), walk::KIND_FILE),
                ("empty".into(), walk::KIND_DIR),
                ("sub".into(), walk::KIND_DIR)
            ]
        );
        let sub = list(&zip, "sub").unwrap();
        assert_eq!(sub.len(), 2);
        assert!(list(&zip, "missing").is_err());
        let opened = extract_one(&zip.join("sub").join("b.txt")).unwrap();
        assert_eq!(std::fs::read(opened).unwrap(), b"two");
    }

    #[test]
    fn file_operations_refuse_paths_inside_an_archive() {
        use crate::file_ops::{Operation, touches_archive};
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("a.zip");
        make_zip(&zip, &[("x.txt", b"x")]);
        let inner = zip.join("x.txt");
        assert!(touches_archive(&Operation::Rename { path: inner.clone(), name: "y.txt".into() }));
        assert!(touches_archive(&Operation::Recycle { paths: vec![inner.clone()] }));
        assert!(touches_archive(&Operation::Copy { paths: vec![dir.path().join("b")], folder: zip.join("sub") }));
        assert!(touches_archive(&Operation::NewFolder { folder: zip.join("sub"), name: "n".into() }));
        // The ZIP file itself is an ordinary file.
        assert!(!touches_archive(&Operation::Recycle { paths: vec![zip.clone()] }));
        assert!(!touches_archive(&Operation::Rename { path: zip, name: "b.zip".into() }));
    }

    #[test]
    fn extraction_rejects_escapes_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let zip = dir.path().join("pack.zip");
        make_zip(
            &zip,
            &[
                ("ok.txt", b"fine"),
                ("../escape.txt", b"bad"),
                ("C:/abs.txt", b"bad"),
                ("dir/../../up.txt", b"bad"),
                ("CON", b"bad"),
            ],
        );
        // The obvious folder name is taken: extraction picks a new one.
        std::fs::create_dir(dir.path().join("pack")).unwrap();
        std::fs::write(dir.path().join("pack").join("ok.txt"), b"keep").unwrap();
        let done = extract(&zip, &AtomicBool::new(false)).unwrap();
        assert_eq!(done.folder, dir.path().join("pack 2"));
        assert_eq!(done.files, 1);
        assert_eq!(done.skipped, 4);
        assert_eq!(std::fs::read(done.folder.join("ok.txt")).unwrap(), b"fine");
        assert_eq!(std::fs::read(dir.path().join("pack").join("ok.txt")).unwrap(), b"keep");
        assert!(!dir.path().join("escape.txt").exists());
        assert!(!dir.path().join("up.txt").exists());
        // Listing never shows unsafe names either.
        assert_eq!(list(&zip, "").unwrap().len(), 1);
    }

    #[test]
    fn compress_round_trips_and_skips_nothing_it_should_keep() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("notes");
        std::fs::create_dir_all(folder.join("inner")).unwrap();
        std::fs::write(folder.join("a.md"), b"# A").unwrap();
        std::fs::write(folder.join("inner").join("b.txt"), b"B").unwrap();
        std::fs::write(dir.path().join("notes.zip"), b"existing").unwrap();
        let (zip, count) = compress(std::slice::from_ref(&folder), &AtomicBool::new(false)).unwrap();
        assert_eq!(zip, dir.path().join("notes 2.zip"), "never replaces a file");
        assert_eq!(std::fs::read(dir.path().join("notes.zip")).unwrap(), b"existing");
        assert_eq!(count, 4);
        let entries = list(&zip, "notes").unwrap();
        assert_eq!(entries.len(), 2);
        // A stopped compression leaves no partial archive.
        let stopped = compress(&[folder], &AtomicBool::new(true));
        assert!(stopped.is_err());
        assert!(!dir.path().join("notes 3.zip").exists());
    }
}
