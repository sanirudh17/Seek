use gpui::{Hsla, RenderImage};
use std::{path::Path, sync::Arc};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum Kind {
    Folder,
    Word,
    Excel,
    Powerpoint,
    Pdf,
    Text,
    Code,
    Archive,
    Audio,
    Video,
    Executable,
    Image,
    Generic,
}
pub fn kind(path: &Path, folder: bool) -> Kind {
    if folder {
        return Kind::Folder;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name == ".env"
        || name.starts_with(".env.")
        || name.ends_with(".env")
        || name == "dockerfile"
        || name.starts_with("dockerfile.")
        || matches!(
            name.as_str(),
            "makefile"
                | "gemfile"
                | "rakefile"
                | ".gitignore"
                | ".gitattributes"
                | ".gitconfig"
                | ".editorconfig"
        )
    {
        return Kind::Code;
    }
    if matches!(name.as_str(), "readme" | "license" | "changelog") {
        return Kind::Text;
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "doc" | "docx" | "docm" | "dot" | "dotx" | "odt" => Kind::Word,
        "xls" | "xlsx" | "xlsm" | "csv" | "tsv" | "ods" => Kind::Excel,
        "ppt" | "pptx" | "pptm" | "pps" | "ppsx" | "ppsm" | "pot" | "potx" | "potm" | "ppam"
        | "sldx" | "sldm" | "odp" => Kind::Powerpoint,
        "pdf" => Kind::Pdf,
        "txt" | "md" | "markdown" | "rtf" | "log" => Kind::Text,
        "rs" | "py" | "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "c" | "cc"
        | "cpp" | "cxx" | "h" | "hpp" | "hxx" | "cs" | "go" | "java" | "swift" | "html" | "htm"
        | "xhtml" | "css" | "scss" | "sass" | "less" | "json" | "jsonc" | "xml" | "xaml"
        | "csproj" | "fsproj" | "vbproj" | "props" | "targets" | "plist" | "rss" | "atom"
        | "yaml" | "yml" | "toml" | "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "psd1"
        | "bat" | "cmd" | "sql" | "vue" | "svelte" | "dart" | "kt" | "kts" | "rb" | "rake"
        | "gemspec" | "php" | "phtml" | "lua" | "dockerfile" | "ini" | "conf" | "cfg"
        | "properties" | "diff" | "patch" | "env" => Kind::Code,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "iso" => Kind::Archive,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" | "mid" => Kind::Audio,
        "mp4" | "mov" | "m4v" | "mkv" | "avi" | "webm" | "wmv" | "mpeg" | "mpg" | "3gp" => {
            Kind::Video
        }
        "exe" | "msi" | "com" | "dll" => Kind::Executable,
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "heic" | "heif" | "svg" | "tif"
        | "tiff" | "avif" | "ico" => Kind::Image,
        _ => Kind::Generic,
    }
}
/// Windows' icon for each file type, by lowercase extension, fetched once
/// per type as soon as a folder's rows arrive. Rows show it until (and for
/// most types instead of) a per-file shell icon, so a folder's icons appear
/// with its rows rather than one by one as each file is asked about.
static TYPE_ICONS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<String, Option<Arc<RenderImage>>>>,
> = std::sync::LazyLock::new(Default::default);

/// Types whose icon belongs to each file, not to the type.
fn per_file(extension: &str) -> bool {
    matches!(
        extension,
        "" | "exe" | "lnk" | "ico" | "url" | "cur" | "ani" | "scr" | "msc" | "appref-ms" | "website"
    )
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// The type's icon, once fetched.
pub fn type_icon(path: &Path, folder: bool) -> Option<Arc<RenderImage>> {
    if folder {
        return None;
    }
    let extension = extension(path);
    if per_file(&extension) {
        return None;
    }
    TYPE_ICONS.lock().ok()?.get(&extension).cloned().flatten()
}

/// Types among these files not fetched or being fetched yet; they are
/// marked as being fetched.
pub fn unfetched_types<'a>(files: impl Iterator<Item = (&'a Path, bool)>) -> Vec<String> {
    let Ok(mut known) = TYPE_ICONS.lock() else {
        return vec![];
    };
    let mut wanted = vec![];
    for (path, folder) in files {
        if folder {
            continue;
        }
        let extension = extension(path);
        if per_file(&extension) || known.contains_key(&extension) {
            continue;
        }
        known.insert(extension.clone(), None);
        wanted.push(extension);
    }
    wanted
}

/// Fetches type icons on the calling (background) thread.
pub fn fetch_types(extensions: Vec<String>) {
    use windows::Win32::System::Com::*;
    let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    for extension in extensions {
        let icon = crate::media::association_icon(&extension).ok();
        if let Ok(mut known) = TYPE_ICONS.lock() {
            known.insert(extension, icon);
        }
    }
    if initialized {
        unsafe { CoUninitialize() };
    }
}

/// The folder in the colour of the theme in use, for every view.
struct FolderArt {
    front: [Hsla; 3],
    small: Arc<RenderImage>,
    large: Arc<RenderImage>,
}
static FOLDER: std::sync::RwLock<Option<FolderArt>> = std::sync::RwLock::new(None);

/// The back, and the front from top to bottom, of a folder on a theme whose
/// accent is `accent`: the accent itself, softened a little, with the front
/// always clearly lighter than the back so the shape reads at 16 px.
fn folder_colors(accent: Hsla, dark: bool) -> [Hsla; 3] {
    let base = if dark { accent.l.clamp(0.50, 0.57) } else { accent.l.clamp(0.44, 0.52) };
    let keep = if dark { 0.58 } else { 0.46 };
    let at = |l: f32, s: f32| Hsla { l, s: accent.s * s * keep, a: 1., ..accent };
    [at(base - 0.18, 0.90), at(base + 0.11, 1.05), at(base, 1.)]
}

/// Draws the folder for a theme; nothing is drawn again for the same colour.
pub fn color_folders(accent: Hsla, dark: bool) {
    let front = folder_colors(accent, dark);
    if FOLDER.read().unwrap().as_ref().is_some_and(|art| art.front == front) {
        return;
    }
    let art = FolderArt { front, small: folder_image(front, 40), large: folder_image(front, 256) };
    *FOLDER.write().unwrap() = Some(art);
}

fn folder_image([back, top, bottom]: [Hsla; 3], edge: u32) -> Arc<RenderImage> {
    let hex = |c: Hsla| {
        let c = gpui::Rgba::from(c);
        let part = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
        format!("#{:02x}{:02x}{:02x}", part(c.r), part(c.g), part(c.b))
    };
    let svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{edge}" height="{edge}" viewBox="0 0 64 64"><defs><linearGradient id="f" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{}"/><stop offset="1" stop-color="{}"/></linearGradient></defs><path d="M4 17a7 7 0 0 1 7-7h11.6a7 7 0 0 1 5 2.1l2.7 2.8a4 4 0 0 0 2.9 1.2H53a7 7 0 0 1 7 7V48H4z" fill="{}"/><rect x="4" y="22" width="56" height="33" rx="7" fill="url(#f)"/></svg>"##,
        hex(top),
        hex(bottom),
        hex(back),
    );
    let tree = resvg::usvg::Tree::from_str(&svg, &resvg::usvg::Options::default()).expect("folder icon");
    let mut pixels = resvg::tiny_skia::Pixmap::new(edge, edge).unwrap();
    resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixels.as_mut());
    let mut cell = image::RgbaImage::new(edge, edge);
    for (to, from) in cell.pixels_mut().zip(pixels.data().chunks_exact(4)) {
        *to = image::Rgba([from[2], from[1], from[0], from[3]]);
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(cell)]))
}

#[derive(Clone)]
pub struct Atlas {
    cells: Arc<Vec<Arc<RenderImage>>>,
}
impl Atlas {
    /// One embedded SVG sprite is rasterized once on the startup worker. The
    /// resulting cells enter GPUI's GPU image atlas and are shared by all views.
    #[cfg(test)]
    pub fn new() -> Self {
        Self::bundled().with_shell()
    }
    pub fn bundled() -> Self {
        let tree = resvg::usvg::Tree::from_data(
            include_bytes!("../assets/file-icons.svg"),
            &resvg::usvg::Options::default(),
        )
        .expect("bundled icon sprite");
        let mut pixels = resvg::tiny_skia::Pixmap::new(13 * 256, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixels.as_mut(),
        );
        let images: Vec<_> = (0..13)
            .map(|i| {
                let mut cell = image::RgbaImage::new(256, 256);
                for y in 0..256 {
                    for x in 0..256 {
                        let at = ((y * 13 * 256 + i * 256 + x) * 4) as usize;
                        let b = &pixels.data()[at..at + 4];
                        cell.put_pixel(x, y, image::Rgba([b[2], b[1], b[0], b[3]]));
                    }
                }
                Arc::new(RenderImage::new(vec![image::Frame::new(cell)]))
            })
            .collect();
        Self {
            cells: Arc::new(images),
        }
    }
    pub fn with_shell(self) -> Self {
        let mut images = self.cells.as_ref().clone();
        // Windows owns file-association artwork; folders and the sidebar's
        // places are Seek's own, in the theme's colour.
        // Bundled cells remain fallbacks when an association/provider is absent.
        use windows::Win32::System::Com::*;
        let initialized = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        if initialized {
            for (kind, ext) in [
                (Kind::Word, "docx"),
                (Kind::Excel, "xlsx"),
                (Kind::Powerpoint, "pptx"),
                (Kind::Pdf, "pdf"),
                (Kind::Text, "txt"),
                (Kind::Code, "json"),
                (Kind::Archive, "zip"),
                (Kind::Audio, "mp3"),
                (Kind::Video, "mp4"),
                (Kind::Executable, "exe"),
                (Kind::Image, "png"),
                (Kind::Generic, "xyz"),
            ] {
                if let Ok(image) = crate::media::association_icon(ext) {
                    images[kind as usize] = image;
                }
            }
            unsafe {
                CoUninitialize();
            }
        }
        Self {
            cells: Arc::new(images),
        }
    }
    pub fn get(&self, kind: Kind) -> Arc<RenderImage> {
        self.sized(kind, 16.)
    }
    /// The icon for something drawn `size` logical pixels wide.
    pub fn sized(&self, kind: Kind, size: f32) -> Arc<RenderImage> {
        if kind == Kind::Folder
            && let Some(art) = FOLDER.read().unwrap().as_ref()
        {
            return if size > 24. { art.large.clone() } else { art.small.clone() };
        }
        self.cells[kind as usize].clone()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extensions_are_case_insensitive_and_markdown_is_text() {
        assert_eq!(kind(Path::new("a.DOCX"), false), Kind::Word);
        assert_eq!(kind(Path::new("a.md"), false), Kind::Text);
        assert_eq!(kind(Path::new("a.mp4"), false), Kind::Video);
        assert_eq!(kind(Path::new("folder.exe"), true), Kind::Folder);
        assert_eq!(kind(Path::new("a.unknown"), false), Kind::Generic);
    }
    #[test]
    fn a_folder_wears_every_theme_and_keeps_its_shape() {
        for named in crate::appearance::PALETTES {
            for dark in [true, false] {
                let mut settings = crate::settings::Settings::default();
                crate::appearance::apply_palette(&mut settings, named.id);
                let p = crate::appearance::surfaces(&settings, dark, false);
                let [back, top, bottom] = folder_colors(p.accent, dark);
                assert!(top.l > bottom.l && bottom.l - back.l > 0.15, "{} dark {dark}", named.id);
                let seen = crate::appearance::contrast(bottom, p.pane);
                assert!(seen >= 1.9, "{} dark {dark}: {seen:.2}", named.id);
                assert!(!folder_image([back, top, bottom], 40).as_bytes(0).unwrap().is_empty());
            }
        }
    }
    #[test]
    fn sprite_has_all_cells() {
        let a = Atlas::new();
        for k in [Kind::Folder, Kind::Word, Kind::Image, Kind::Generic] {
            assert!(!a.get(k).as_bytes(0).unwrap().is_empty());
        }
    }
}
