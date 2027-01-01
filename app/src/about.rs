//! What a file is, told to the agent asked about it. Every kind of file has
//! something to tell: its details as Windows knows them, its text, the
//! picture itself, still frames of a video, or who made and signed a program.
//! Only files are read here; nothing is run and nothing is sent.
use std::{
    io::Read,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub struct Picture {
    pub caption: String,
    pub jpeg: Vec<u8>,
}
pub struct About {
    pub text: String,
    /// Whether text was left out.
    pub short: bool,
    pub pictures: Vec<Picture>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Program,
    Picture,
    Video,
    Sound,
    Other,
}

pub fn what(path: &Path) -> What {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase();
    match ext.as_str() {
        "exe" | "msi" | "msix" | "msixbundle" | "appx" | "appxbundle" | "dll" | "scr" | "msp" | "apk" | "dmg" | "deb"
        | "rpm" | "appimage" => What::Program,
        "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "heic" | "heif" | "tif" | "tiff" | "avif" | "ico" | "psd" => {
            What::Picture
        }
        "mp3" | "flac" | "wav" | "m4a" | "aac" | "ogg" | "opus" | "wma" => What::Sound,
        _ if crate::video_edit::is_video(path) => What::Video,
        _ => What::Other,
    }
}

/// The longest side of a picture sent.
const EDGE: u32 = 1280;

/// What `path` holds: up to `most` characters and `pictures` pictures.
pub fn gather(path: &Path, most: usize, pictures: usize, stop: &AtomicBool) -> Result<About, String> {
    let meta = crate::content::shareable(path)?;
    let cancelled = || stop.load(Ordering::Relaxed);
    let mut text = details(path, &meta);
    let mut shown = vec![];
    let mut body = String::new();
    match what(path) {
        What::Program => {
            text.push_str(&says_of_itself(path));
            if let Some(publisher) = signed_by(path) {
                text.push_str(&format!("Digitally signed by: {publisher}\n"));
            } else {
                text.push_str("Digitally signed by: no valid signature\n");
            }
            if let Some(from) = downloaded_from(path) {
                text.push_str(&format!("Downloaded from: {from}\n"));
            }
            let pages = pages_inside(path, stop);
            if !pages.is_empty() {
                text.push_str(&format!("GitHub addresses inside it that share its name: {}\n", pages.join(", ")));
            }
        }
        What::Picture => {
            if pictures > 0
                && let Some(jpeg) = picture(path).and_then(|p| jpeg(p, EDGE))
            {
                shown.push(Picture { caption: "the picture".into(), jpeg });
            }
            if let Ok(words) = crate::content::read_one(path, &cancelled)
                && !words.trim().is_empty()
            {
                body = format!("Words read in the picture:\n{}", words.trim());
            }
        }
        What::Video => {
            shown = frames(path, pictures, stop);
            if !shown.is_empty() {
                text.push_str("Still frames, evenly spread over the video, are attached. Its sound is not included.\n");
            }
        }
        What::Sound => text.push_str("The sound itself is not included.\n"),
        What::Other => {
            if crate::archive::format(path).is_some_and(|(format, _)| format == crate::archive::Format::Zip)
                && let Ok(list) = crate::archive::contents(path)
            {
                body = format!("An archive of {} files. At its top:\n", list.files);
                for entry in &list.entries {
                    body.push_str(&format!("{}{} ({} bytes)\n", entry.name, if entry.folder { "\\" } else { "" }, entry.bytes));
                }
            } else {
                match crate::content::read_one(path, &cancelled) {
                    Ok(found) if !found.trim().is_empty() => body = found.trim().to_string(),
                    _ => {
                        // A scanned PDF or a drawing: its first page as Windows shows it.
                        if pictures > 0
                            && let Some(jpeg) = thumbnail(path).and_then(|p| jpeg(p, EDGE))
                        {
                            shown.push(Picture { caption: "its first page or preview".into(), jpeg });
                        } else {
                            body = words_inside(path);
                        }
                    }
                }
            }
        }
    }
    if cancelled() {
        return Err("Stopped".into());
    }
    let short = match body.char_indices().nth(most) {
        Some((end, _)) => {
            body.truncate(end);
            true
        }
        None => false,
    };
    if !body.is_empty() {
        text.push('\n');
        text.push_str(&body);
    }
    Ok(About { text, short, pictures: shown })
}

/// Type, size, dates, and what Windows reads from the file itself: a
/// program's product and maker, a song's artist, a video's length.
fn details(path: &Path, meta: &std::fs::Metadata) -> String {
    use windows::{
        Win32::{
            System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize},
            UI::Shell::{
                IShellItem2,
                PropertiesSystem::{PDFF_DEFAULT, PSFormatForDisplayAlloc, PSGetPropertyKeyFromName},
                SHCreateItemFromParsingName,
            },
        },
        core::HSTRING,
    };
    // Not where a photo was taken or who last saved a document.
    const WANTED: &[(&str, &str)] = &[
        ("Type", "System.ItemTypeText"),
        ("Title", "System.Title"),
        ("Subject", "System.Subject"),
        ("Author", "System.Author"),
        ("Comment", "System.Comment"),
        ("Artist", "System.Music.Artist"),
        ("Album", "System.Music.AlbumTitle"),
        ("Length", "System.Media.Duration"),
        ("Frame width", "System.Video.FrameWidth"),
        ("Frame height", "System.Video.FrameHeight"),
        ("Dimensions", "System.Image.Dimensions"),
        ("Taken", "System.Photo.DateTaken"),
        ("Camera", "System.Photo.CameraModel"),
        ("Pages", "System.Document.PageCount"),
    ];
    let mut out = format!("Size: {} bytes\n", meta.len());
    unsafe {
        let ready = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let plain = path.to_string_lossy();
        let plain = plain.trim_start_matches(r"\\?\");
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(plain), None) {
            for (label, name) in WANTED {
                let mut key = Default::default();
                if PSGetPropertyKeyFromName(&HSTRING::from(*name), &mut key).is_err() {
                    continue;
                }
                let Ok(value) = item.GetProperty(&key) else { continue };
                if value.is_empty() {
                    continue;
                }
                let Ok(shown) = PSFormatForDisplayAlloc(&key, &value, PDFF_DEFAULT) else { continue };
                let words = shown.to_string().unwrap_or_default();
                CoTaskMemFree(Some(shown.0 as _));
                // Windows wraps numbers in marks of direction.
                let words: String = words.chars().filter(|c| !matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}')).collect();
                let words = words.trim();
                if !words.is_empty() {
                    out.push_str(&format!("{label}: {}\n", words.chars().take(400).collect::<String>()));
                }
            }
        }
        if ready {
            CoUninitialize();
        }
    }
    out
}

/// What a program calls itself, such as "Microsoft Edge".
pub fn program_title(path: &Path) -> Option<String> {
    let said = says_of_itself(path);
    let line = |label: &str| said.lines().find_map(|l| l.strip_prefix(label)).map(str::to_string);
    line("Description: ")
        .or_else(|| line("Product: "))
        .map(|t| t.replace(['®', '™'], ""))
        .filter(|t| t.chars().count() <= 48)
}

/// The product, maker and version written into a program.
fn says_of_itself(path: &Path) -> String {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let name: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut out = String::new();
    unsafe {
        let size = GetFileVersionInfoSizeW(name.as_ptr(), std::ptr::null_mut());
        // Aligned for the tables inside.
        let mut block = vec![0u32; (size as usize).div_ceil(4)];
        if size == 0 || GetFileVersionInfoW(name.as_ptr(), 0, size, block.as_mut_ptr().cast()) == 0 {
            return out;
        }
        let find = |what: &str| -> Option<&[u16]> {
            let what: Vec<u16> = what.encode_utf16().chain(Some(0)).collect();
            let (mut at, mut length) = (std::ptr::null_mut(), 0u32);
            let found = VerQueryValueW(block.as_ptr().cast(), what.as_ptr(), &mut at, &mut length) != 0;
            (found && !at.is_null() && length > 0).then(|| std::slice::from_raw_parts(at as *const u16, length as usize))
        };
        // Each language's words are in a table named by its number; this
        // length is in bytes, two numbers of two.
        let (language, page) = find(r"\VarFileInfo\Translation").filter(|t| t.len() >= 4).map_or((0x0409, 0x04b0), |t| (t[0], t[1]));
        for (label, key) in [
            ("Product", "ProductName"),
            ("Description", "FileDescription"),
            ("Company", "CompanyName"),
            ("Copyright", "LegalCopyright"),
            ("Version", "ProductVersion"),
            ("Comments", "Comments"),
        ] {
            let Some(words) = find(&format!(r"\StringFileInfo\{language:04x}{page:04x}\{key}")) else { continue };
            // Some programs give a length that runs into the next entry.
            let words = words.split(|c| *c == 0).find(|w| !w.is_empty()).unwrap_or(&[]);
            let words = String::from_utf16_lossy(words);
            let words = words.trim_matches(|c: char| c == '\0' || c.is_whitespace());
            if !words.is_empty() {
                out.push_str(&format!("{label}: {}\n", words.chars().take(400).collect::<String>()));
            }
        }
    }
    out
}

/// Who signed a program, when Windows trusts the signature. Asks nothing of
/// the network.
fn signed_by(path: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Security::{
        Cryptography::{CERT_NAME_SIMPLE_DISPLAY_TYPE, CertGetNameStringW},
        WinTrust::*,
    };
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    unsafe {
        let mut file: WINTRUST_FILE_INFO = std::mem::zeroed();
        file.cbStruct = std::mem::size_of::<WINTRUST_FILE_INFO>() as u32;
        file.pcwszFilePath = wide.as_ptr();
        let mut data: WINTRUST_DATA = std::mem::zeroed();
        data.cbStruct = std::mem::size_of::<WINTRUST_DATA>() as u32;
        data.dwUIChoice = WTD_UI_NONE;
        data.fdwRevocationChecks = WTD_REVOKE_NONE;
        data.dwUnionChoice = WTD_CHOICE_FILE;
        data.Anonymous.pFile = &mut file;
        data.dwStateAction = WTD_STATEACTION_VERIFY;
        data.dwProvFlags = WTD_CACHE_ONLY_URL_RETRIEVAL;
        let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
        let none = -1isize as windows_sys::Win32::Foundation::HWND;
        let trusted = WinVerifyTrust(none, &mut action, (&raw mut data).cast()) == 0;
        let mut name = None;
        if trusted {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            let signer = if provider.is_null() { std::ptr::null_mut() } else { WTHelperGetProvSignerFromChain(provider, 0, 0, 0) };
            if !signer.is_null() && (*signer).csCertChain > 0 && !(*signer).pasCertChain.is_null() {
                let mut text = [0u16; 256];
                let length = CertGetNameStringW(
                    (*(*signer).pasCertChain).pCert,
                    CERT_NAME_SIMPLE_DISPLAY_TYPE,
                    0,
                    std::ptr::null(),
                    text.as_mut_ptr(),
                    text.len() as u32,
                );
                if length > 1 {
                    name = Some(String::from_utf16_lossy(&text[..length as usize - 1]));
                }
            }
        }
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(none, &mut action, (&raw mut data).cast());
        name
    }
}

/// The site a browser noted when it saved the file. Only the site is told
/// (and the repository on GitHub): the rest of an address can hold a key.
fn downloaded_from(path: &Path) -> Option<String> {
    let mut stream = path.as_os_str().to_owned();
    stream.push(":Zone.Identifier");
    let mut text = String::new();
    std::fs::File::open(stream).ok()?.take(16 * 1024).read_to_string(&mut text).ok()?;
    ["ReferrerUrl=", "HostUrl="].iter().find_map(|key| text.lines().find_map(|line| site(line.trim().strip_prefix(key)?)))
}
fn site(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let rest = rest.split(['?', '#']).next()?;
    let mut parts = rest.split('/');
    // Never a name or password written before the site.
    let host = parts.next()?.rsplit('@').next()?.split(':').next()?;
    if host.is_empty() {
        return None;
    }
    if host.eq_ignore_ascii_case("github.com")
        && let (Some(owner), Some(name)) = (parts.next(), parts.next())
        && !owner.is_empty()
        && !name.is_empty()
    {
        return Some(format!("github.com/{owner}/{name}"));
    }
    Some(host.to_string())
}

/// Repositories named inside a program whose own name is in the file's: the
/// others are those of the libraries it is built from.
fn pages_inside(path: &Path, stop: &AtomicBool) -> Vec<String> {
    const MARK: &[u8] = b"github.com/";
    let words = name_words(&path.file_stem().unwrap_or_default().to_string_lossy());
    let Ok(mut file) = std::fs::File::open(path) else { return vec![] };
    let mut found: Vec<String> = vec![];
    let mut chunk = vec![0u8; 4 * 1024 * 1024];
    let mut kept = 0;
    // The first 128 MB are plenty for one that names its page.
    for _ in 0..32 {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let read = match file.read(&mut chunk[kept..]) {
            Ok(0) | Err(_) => break,
            Ok(read) => read,
        };
        let end = kept + read;
        for at in (0..end.saturating_sub(MARK.len())).filter(|&at| chunk[at] == b'g' && chunk[at..].starts_with(MARK)) {
            let rest = &chunk[at + MARK.len()..end.min(at + MARK.len() + 140)];
            let length = rest
                .iter()
                .position(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/')))
                .unwrap_or(rest.len());
            let text = String::from_utf8_lossy(&rest[..length]).into_owned();
            let mut parts = text.split('/');
            let (Some(owner), Some(name)) = (parts.next(), parts.next()) else { continue };
            let name = name.trim_end_matches(".git").trim_end_matches('.');
            let page = format!("github.com/{owner}/{name}");
            if !owner.is_empty() && !name.is_empty() && !found.contains(&page) && {
                let of = name_words(name);
                of.iter().any(|w| words.contains(w))
            } {
                found.push(page);
            }
        }
        if found.len() >= 6 {
            break;
        }
        // An address can lie across two reads.
        kept = end.min(160);
        chunk.copy_within(end - kept..end, 0);
    }
    found.truncate(6);
    found
}
/// The words of a name that say something: not "setup", "x64" or a version.
fn name_words(name: &str) -> Vec<String> {
    const PLAIN: &[&str] = &[
        "setup", "install", "installer", "windows", "win", "win32", "win64", "x64", "x86", "amd64", "arm64", "portable",
        "nightly", "beta", "release", "latest", "desktop", "app", "code", "user", "msvc", "the",
    ];
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2 && !PLAIN.contains(w) && w.chars().any(|c| c.is_alphabetic()))
        .map(str::to_string)
        .collect()
}

/// Readable words in a file that isn't text, enough to recognise it.
fn words_inside(path: &Path) -> String {
    const MOST: usize = 6000;
    let mut bytes = vec![];
    if std::fs::File::open(path).and_then(|f| f.take(512 * 1024).read_to_end(&mut bytes)).is_err() || bytes.is_empty() {
        return String::new();
    }
    if !bytes.contains(&0)
        && let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().saturating_sub(4)])
    {
        return text.to_string();
    }
    let start: Vec<String> = bytes.iter().take(16).map(|b| format!("{b:02x}")).collect();
    let mut out = format!("It is not text. It starts with the bytes {}. Readable words inside:\n", start.join(" "));
    let mut run = String::new();
    // Every other byte is zero where the words are UTF-16.
    let mut skipped = false;
    // The closing line break ends the last run.
    for &b in bytes.iter().chain(b"\n") {
        if b == 0 && !skipped && !run.is_empty() {
            skipped = true;
            continue;
        }
        skipped = false;
        if b.is_ascii_graphic() || b == b' ' {
            run.push(b as char);
            continue;
        }
        if run.trim().len() >= 6 {
            out.push_str(run.trim());
            out.push('\n');
        }
        run.clear();
        if out.len() >= MOST {
            break;
        }
    }
    out
}

fn jpeg(picture: image::DynamicImage, edge: u32) -> Option<Vec<u8>> {
    let picture = if picture.width().max(picture.height()) > edge {
        picture.resize(edge, edge, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    // On white: JPEG has no transparency, and black hides dark lettering.
    let mut flat = image::RgbImage::from_pixel(picture.width(), picture.height(), image::Rgb([255, 255, 255]));
    for (x, y, pixel) in picture.to_rgba8().enumerate_pixels() {
        let alpha = u32::from(pixel[3]);
        let over = |c: u8| ((u32::from(c) * alpha + 255 * (255 - alpha)) / 255) as u8;
        flat.put_pixel(x, y, image::Rgb([over(pixel[0]), over(pixel[1]), over(pixel[2])]));
    }
    let mut out = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode_image(&flat).ok()?;
    Some(out)
}
fn picture(path: &Path) -> Option<image::DynamicImage> {
    if crate::image_tools::readable(path)
        && let Ok(found) = crate::image_tools::decode(path)
    {
        return Some(found);
    }
    thumbnail(path)
}
/// The file as Windows' own previews draw it.
fn thumbnail(path: &Path) -> Option<image::DynamicImage> {
    let key = crate::media::Key {
        path: path.to_path_buf(),
        mtime: 0,
        size: 0,
        edge: 1024,
        details: false,
        text_preview: false,
        folder: false,
    };
    let drawn: Arc<gpui::RenderImage> = crate::media::document_thumbnail(&key).ok()?;
    let size = drawn.size(0);
    let mut bytes = drawn.as_bytes(0)?.to_vec();
    for pixel in bytes.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes).map(image::DynamicImage::ImageRgba8)
}

/// `count` still frames spread over a video, or its thumbnail without FFmpeg.
fn frames(path: &Path, count: usize, stop: &AtomicBool) -> Vec<Picture> {
    if count == 0 {
        return vec![];
    }
    let length = crate::video_edit::probe_fast(path).map(|info| info.duration).unwrap_or(0.);
    let times: Vec<f64> = (0..count).map(|i| length * (i as f64 + 0.5) / count as f64).collect();
    let mut found = vec![];
    if length > 0. && crate::video_edit::ffmpeg_path().is_some() {
        // Three at a time: each starts a small program of its own.
        for some in times.chunks(3) {
            if stop.load(Ordering::Relaxed) {
                return found;
            }
            std::thread::scope(|scope| {
                let jobs: Vec<_> = some
                    .iter()
                    .map(|&at| scope.spawn(move || {
                        let frame = crate::video_edit::extract_frame(path, at, 768, 0).ok()?;
                        let jpeg = jpeg(image::DynamicImage::ImageRgba8(frame), 768)?;
                        Some(Picture { caption: format!("the frame at {}", crate::video_edit::format_timecode(at)), jpeg })
                    }))
                    .collect();
                found.extend(jobs.into_iter().filter_map(|job| job.join().ok().flatten()));
            });
        }
    }
    if found.is_empty()
        && let Some(jpeg) = thumbnail(path).and_then(|p| jpeg(p, 768))
    {
        found.push(Picture { caption: "one frame".into(), jpeg });
    }
    found
}

pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let n = three.iter().fold(0u32, |n, b| (n << 8) | u32::from(*b)) << (8 * (3 - three.len()));
        for i in 0..4 {
            out.push(if i <= three.len() { LETTERS[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn addresses_give_away_only_the_site() {
        assert_eq!(site("https://github.com/someone/tool/releases/tag/v1?x=1").as_deref(), Some("github.com/someone/tool"));
        assert_eq!(site("https://me:pass@files.example.com:8080/private/abc?key=1").as_deref(), Some("files.example.com"));
        assert_eq!(site("about:internet"), None);
        assert_eq!(name_words("Lantern-1.0.6-x64-setup"), ["lantern"]);
        assert_eq!((base64(b"M"), base64(b"Ma"), base64(b"Man")), ("TQ==".into(), "TWE=".into(), "TWFu".into()));
    }
    #[test]
    fn every_kind_of_file_has_something_to_tell_except_protected_ones() {
        let folder = tempfile::tempdir().unwrap();
        let stop = AtomicBool::new(false);
        let file = |name: &str, bytes: &[u8]| {
            let path = folder.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let mut odd = vec![0u8, 1, 2, 3];
        odd.extend(b"Made by Aster Labs\0");
        let odd = gather(&file("thing.xyz", &odd), 5000, 2, &stop).unwrap();
        assert!(odd.text.contains("Made by Aster Labs"), "{}", odd.text);
        assert!(gather(&file("notes.unknown", b"Plain words here"), 5000, 0, &stop).unwrap().text.contains("Plain words"));
        let mut drawn = vec![];
        image::DynamicImage::new_rgba8(2000, 20).write_to(&mut std::io::Cursor::new(&mut drawn), image::ImageFormat::Png).unwrap();
        let drawn = gather(&file("drawn.png", &drawn), 5000, 1, &stop).unwrap();
        assert_eq!(image::load_from_memory(&drawn.pictures[0].jpeg).unwrap().width(), EDGE);
        // A program is described from its own details, signature and all.
        let shell = Path::new(&std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let shell = gather(&shell, 5000, 1, &stop).unwrap();
        assert!(shell.text.contains("Company: Microsoft") && shell.text.contains("signed by: Microsoft"), "{}", shell.text);
        assert!(gather(&file("server.pem", b"key"), 5000, 1, &stop).is_err());
        assert!(gather(&file(".env", b"A=1"), 5000, 1, &stop).is_err());
    }
}
