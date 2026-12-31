//! The words in a screenshot, read by Windows' own text recognition, on this
//! PC. Only a contents search reads them, and it keeps what it read in the
//! encrypted document text cache, so nothing runs while Seek is idle.
use std::path::Path;

/// The largest screenshot read. A 4K PNG is often past the text limit.
pub const MAX: u64 = 16 * 1024 * 1024;

/// Whether this file is a screenshot a contents search reads.
pub fn reads(path: &Path) -> bool {
    let picture = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "webp", "bmp"].iter().any(|kind| e.eq_ignore_ascii_case(kind)));
    picture
        && path.parent().zip(path.file_name()).is_some_and(|(folder, name)| {
            // A checked path's `\\?\` prefix doesn't change its last folders.
            crate::organize::is_screenshot(folder, &name.to_string_lossy())
        })
}

pub fn read(bytes: &[u8], cancelled: &impl Fn() -> bool) -> Result<String, String> {
    use windows::{
        Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
        Media::Ocr::OcrEngine,
        Storage::Streams::DataWriter,
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    };
    struct Runtime(bool);
    impl Drop for Runtime {
        fn drop(&mut self) {
            if self.0 {
                unsafe { RoUninitialize() }
            }
        }
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut picture = reader.decode().map_err(|e| e.to_string())?;
    if cancelled() {
        return Err("File timeout or cancelled".into());
    }
    let _runtime = Runtime(unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok());
    let recognize = |picture: image::DynamicImage| -> windows::core::Result<String> {
        let mut pixels = picture.into_rgba8();
        let (width, height) = pixels.dimensions();
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let writer = DataWriter::new()?;
        writer.WriteBytes(&pixels)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &writer.DetachBuffer()?,
            BitmapPixelFormat::Bgra8,
            width as i32,
            height as i32,
        )?;
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()?;
        let mut text = String::new();
        for line in engine.RecognizeAsync(&bitmap)?.join()?.Lines()? {
            text.push_str(&line.Text()?.to_string());
            text.push('\n');
        }
        Ok(text)
    };
    let largest = OcrEngine::MaxImageDimension().unwrap_or(2600);
    if picture.width() > largest || picture.height() > largest {
        picture = picture.resize(largest, largest, image::imageops::FilterType::Triangle);
    }
    recognize(picture).map_err(|e| format!("Windows could not read this screenshot's text: {}", e.message()))
}

#[cfg(test)]
mod tests {
    use super::{read, reads};
    use std::path::Path;
    #[test]
    fn only_screenshots_are_read() {
        for path in [
            r"C:\Users\a\Pictures\Screenshots\one.png",
            r"\\?\C:\Users\a\Pictures\Screenshots\one.PNG",
            r"D:\x\Screenshot 2026-01-02.jpg",
        ] {
            assert!(reads(Path::new(path)), "{path}");
        }
        for path in [r"D:\x\holiday.jpg", r"D:\x\Screenshot notes.txt", r"D:\Screenshots\a.png"] {
            assert!(!reads(Path::new(path)), "{path}");
        }
    }
    #[test]
    fn words_in_a_picture_are_read() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="900" height="200"><rect width="900" height="200" fill="#fff"/><text x="40" y="120" font-family="Arial" font-size="64" fill="#111">Invoice overdue</text></svg>"##;
        let mut options = resvg::usvg::Options::default();
        options.fontdb_mut().load_system_fonts();
        let tree = resvg::usvg::Tree::from_str(svg, &options).unwrap();
        let mut pixels = resvg::tiny_skia::Pixmap::new(900, 200).unwrap();
        resvg::render(&tree, resvg::tiny_skia::Transform::identity(), &mut pixels.as_mut());
        let picture = image::RgbaImage::from_raw(900, 200, pixels.take()).unwrap();
        let mut png = std::io::Cursor::new(vec![]);
        picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
        match read(&png.into_inner(), &|| false) {
            Ok(text) => assert!(text.to_lowercase().contains("invoice"), "{text}"),
            // A PC with no recognition language installed has nothing to test.
            Err(error) => assert!(error.starts_with("Windows could not read"), "{error}"),
        }
    }
}
