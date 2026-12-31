//! What a file says about itself, for a name: when, where and with what a
//! photo was taken, and what a song or a document is called.
use super::places::{self, Place};
use chrono::NaiveDateTime;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub taken: Option<NaiveDateTime>,
    pub place: Option<Place>,
    pub camera: Option<String>,
    pub artist: Option<String>,
    pub title: Option<String>,
    pub album: Option<String>,
    pub track: Option<String>,
}

/// Text from inside a file, made fit for a file name.
pub fn tidy(text: &str) -> Option<String> {
    let text = text.replace(": ", " - ");
    let safe: String = text
        .chars()
        .filter(|c| !"<>\"?*".contains(*c))
        .map(|c| match c {
            '/' | '\\' | ':' | '|' => '-',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let short: String = safe.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    let short = short.trim_matches(|c: char| c == '.' || c.is_whitespace());
    (!short.is_empty()).then(|| short.to_owned())
}

/// Everything the file says. Reads headers and tags, never a whole photo.
pub fn read(path: &Path) -> Details {
    let mut details = Details { taken: crate::media_date::embedded(path).map(|(date, _)| date), ..Default::default() };
    if crate::media_date::is_photo(path) {
        let (place, camera) = photo(path).unwrap_or_default();
        details.place = place;
        details.camera = camera;
    } else {
        let tags = crate::naming::tags(path);
        details.artist = tidy(&tags.artist);
        details.title = tidy(&tags.title);
        details.album = tidy(&tags.album);
        details.track = track(&tags.track);
    }
    details
}

/// "3/12" is track 03.
fn track(text: &str) -> Option<String> {
    let number: u32 = text.split('/').next()?.trim().parse().ok()?;
    (number > 0).then(|| format!("{number:02}"))
}

fn photo(path: &Path) -> Option<(Option<Place>, Option<String>)> {
    let file = std::fs::File::open(path).ok()?;
    let exif = exif::Reader::new().read_from_container(&mut std::io::BufReader::new(file)).ok()?;
    let ascii = |tag| match &exif.get_field(tag, exif::In::PRIMARY)?.value {
        exif::Value::Ascii(parts) => Some(String::from_utf8_lossy(parts.first()?).into_owned()),
        _ => None,
    };
    let degrees = |tag, side, negative: char| {
        let exif::Value::Rational(parts) = &exif.get_field(tag, exif::In::PRIMARY)?.value else {
            return None;
        };
        let value = position(&parts.iter().map(|r| r.to_f64()).collect::<Vec<_>>())?;
        Some(if ascii(side)?.trim().to_uppercase().starts_with(negative) { -value } else { value })
    };
    let place = degrees(exif::Tag::GPSLatitude, exif::Tag::GPSLatitudeRef, 'S')
        .zip(degrees(exif::Tag::GPSLongitude, exif::Tag::GPSLongitudeRef, 'W'))
        .and_then(|(lat, lon)| places::nearest(lat, lon));
    Some((place, ascii(exif::Tag::Model).and_then(|model| tidy(model.trim_matches('\0')))))
}

/// Degrees, minutes and seconds as degrees.
fn position(parts: &[f64]) -> Option<f64> {
    let value = parts.first()? + parts.get(1).unwrap_or(&0.) / 60. + parts.get(2).unwrap_or(&0.) / 3600.;
    value.is_finite().then_some(value)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A JPEG that holds nothing but EXIF: a camera, a date and a position.
    pub(crate) fn photo_at(lat: (u32, u32, u32), south: bool, lon: (u32, u32, u32), west: bool) -> Vec<u8> {
        // TIFF, little endian: IFD0 (Model, ExifIFD, GPSIFD), Exif (date), GPS.
        let mut t: Vec<u8> = b"II*\0\x08\0\0\0".to_vec();
        let entry = |t: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]| {
            t.extend(tag.to_le_bytes());
            t.extend(kind.to_le_bytes());
            t.extend(count.to_le_bytes());
            t.extend(value);
        };
        // Offsets: IFD0 8..50, Exif 50..68, GPS 68..122, then the values.
        let (model, date, lat_at, lon_at) = (122u32, 132u32, 152u32, 176u32);
        t.extend(3u16.to_le_bytes());
        entry(&mut t, 0x0110, 2, 9, model.to_le_bytes());
        entry(&mut t, 0x8769, 4, 1, 50u32.to_le_bytes());
        entry(&mut t, 0x8825, 4, 1, 68u32.to_le_bytes());
        t.extend([0; 4]);
        t.extend(1u16.to_le_bytes());
        entry(&mut t, 0x9003, 2, 20, date.to_le_bytes());
        t.extend([0; 4]);
        t.extend(4u16.to_le_bytes());
        entry(&mut t, 1, 2, 2, [if south { b'S' } else { b'N' }, 0, 0, 0]);
        entry(&mut t, 2, 5, 3, lat_at.to_le_bytes());
        entry(&mut t, 3, 2, 2, [if west { b'W' } else { b'E' }, 0, 0, 0]);
        entry(&mut t, 4, 5, 3, lon_at.to_le_bytes());
        t.extend([0; 4]);
        assert_eq!(t.len(), 122);
        t.extend(b"Pixel: 9\0\0");
        t.extend(b"2026:03:09 14:05:07\0");
        for (d, m, s) in [lat, lon] {
            for part in [d, m, s] {
                t.extend(part.to_le_bytes());
                t.extend(1u32.to_le_bytes());
            }
        }
        let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
        jpeg.extend(((t.len() + 8) as u16).to_be_bytes());
        jpeg.extend(b"Exif\0\0");
        jpeg.extend(t);
        jpeg.extend([0xff, 0xd9]);
        jpeg
    }

    #[test]
    fn a_photo_says_when_where_and_with_what() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("IMG_1.jpg");
        std::fs::write(&path, photo_at((15, 29, 56), false, (73, 49, 40), false)).unwrap();
        let found = read(&path);
        assert_eq!(found.taken.unwrap().to_string(), "2026-03-09 14:05:07");
        assert_eq!(found.place.unwrap().town, "Panjim");
        assert_eq!(found.camera.as_deref(), Some("Pixel - 9"));
        std::fs::write(&path, photo_at((33, 51, 24), true, (151, 12, 55), false)).unwrap();
        assert_eq!(read(&path).place.unwrap().country, "Australia");
        std::fs::write(&path, photo_at((37, 49, 12), false, (122, 28, 42), true)).unwrap();
        assert_eq!(read(&path).place.unwrap().country, "United States");
    }

    #[test]
    fn a_broken_file_only_means_no_details() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.jpg");
        let whole = photo_at((15, 29, 56), false, (73, 49, 40), false);
        for length in 0..whole.len() {
            std::fs::write(&path, &whole[..length]).unwrap();
            read(&path);
        }
        assert_eq!(read(&dir.path().join("gone.jpg")), Details::default());
        assert_eq!(track("3/12").as_deref(), Some("03"));
        assert_eq!(track("0"), None);
        assert_eq!(tidy("AC/DC: Live?").as_deref(), Some("AC-DC - Live"));
    }
}
