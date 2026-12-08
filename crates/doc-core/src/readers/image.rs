//! Pictures: JPEG, PNG, WebP and GIF.
//!
//! The picture itself is decoded by the WebView (its sandboxed image
//! decoders), the same way PDFs are drawn by pdf.js. This reader only reads
//! headers:
//! - the picture's size, so that a small file claiming a huge picture (a
//!   "picture bomb") is refused before anything decodes it;
//! - the EXIF facts a camera stores in a JPEG: camera, time taken, rotation
//!   and location. The location is shown as hidden content, because people
//!   often don't know their photos carry it.
//!
//! Every read is bounds-checked; nothing here can index out of range.

use std::io::{ErrorKind, Read, Seek, SeekFrom};

use crate::budget::{Budget, Ticker};
use crate::detect::Format;
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{DocInfo, Location, clip};

pub struct ImageOut {
    /// Size as displayed, after EXIF rotation.
    pub width: u32,
    pub height: u32,
    pub info: DocInfo,
}

pub fn read<R: Read + Seek>(r: &mut R, format: Format, head: &[u8], budget: &Budget) -> Result<ImageOut> {
    let mut exif = None;
    let (width, height) = match format {
        Format::Png => png_size(head)?,
        Format::Gif => gif_size(head)?,
        Format::Webp => webp_size(head)?,
        Format::Jpeg => {
            let (size, app1) = jpeg_scan(r, budget)?;
            exif = app1;
            size
        }
        _ => return Err(DocError::Internal),
    };
    check_pixels(width, height)?;
    let parsed = exif.as_deref().map(read_exif).unwrap_or_default();
    // Orientations 5-8 turn the picture a quarter, so width and height swap.
    let (width, height) = if matches!(parsed.orientation, Some(5..=8)) { (height, width) } else { (width, height) };
    Ok(ImageOut { width, height, info: parsed.info })
}

fn check_pixels(width: u32, height: u32) -> Result<()> {
    if width == 0 || height == 0 {
        return Err(DocError::Corrupt("picture size"));
    }
    if width > limits::MAX_IMAGE_SIDE
        || height > limits::MAX_IMAGE_SIDE
        || u64::from(width) * u64::from(height) > limits::MAX_IMAGE_PIXELS
    {
        return Err(DocError::TooLarge("picture"));
    }
    Ok(())
}

/// `N` bytes at `at`, if they are all there.
fn bytes<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn png_size(head: &[u8]) -> Result<(u32, u32)> {
    let bad = || DocError::Corrupt("png header");
    if head.get(12..16) != Some(&b"IHDR"[..]) {
        return Err(bad());
    }
    let width = bytes::<4>(head, 16).map(u32::from_be_bytes).ok_or_else(bad)?;
    let height = bytes::<4>(head, 20).map(u32::from_be_bytes).ok_or_else(bad)?;
    Ok((width, height))
}

fn gif_size(head: &[u8]) -> Result<(u32, u32)> {
    let bad = || DocError::Corrupt("gif header");
    let width = bytes::<2>(head, 6).map(u16::from_le_bytes).ok_or_else(bad)?;
    let height = bytes::<2>(head, 8).map(u16::from_le_bytes).ok_or_else(bad)?;
    Ok((u32::from(width), u32::from(height)))
}

fn webp_size(head: &[u8]) -> Result<(u32, u32)> {
    let bad = || DocError::Corrupt("webp header");
    match head.get(12..16) {
        // Lossy: a key frame header after the start code.
        Some(b"VP8 ") => {
            if head.get(23..26) != Some(&[0x9D, 0x01, 0x2A][..]) {
                return Err(bad());
            }
            let width = bytes::<2>(head, 26).map(|b| u16::from_le_bytes(b) & 0x3FFF).ok_or_else(bad)?;
            let height = bytes::<2>(head, 28).map(|b| u16::from_le_bytes(b) & 0x3FFF).ok_or_else(bad)?;
            Ok((u32::from(width), u32::from(height)))
        }
        // Lossless: 14-bit width-1 and height-1 packed after a signature byte.
        Some(b"VP8L") => {
            if head.get(20) != Some(&0x2F) {
                return Err(bad());
            }
            let [b0, b1, b2, b3] = bytes::<4>(head, 21).ok_or_else(bad)?;
            let width = 1 + (u32::from(b0) | (u32::from(b1 & 0x3F) << 8));
            let height = 1 + ((u32::from(b1) >> 6) | (u32::from(b2) << 2) | (u32::from(b3 & 0x0F) << 10));
            Ok((width, height))
        }
        // Extended: 24-bit canvas width-1 and height-1.
        Some(b"VP8X") => {
            let side = |at| bytes::<3>(head, at).map(|[a, b, c]| 1 + u32::from_le_bytes([a, b, c, 0]));
            Ok((side(24).ok_or_else(bad)?, side(27).ok_or_else(bad)?))
        }
        _ => Err(bad()),
    }
}

fn read_exact<R: Read>(r: &mut R, buf: &mut [u8]) -> Result<()> {
    r.read_exact(buf).map_err(|e| {
        if e.kind() == ErrorKind::UnexpectedEof { DocError::Corrupt("picture cut short") } else { e.into() }
    })
}

fn read_array<const N: usize, R: Read>(r: &mut R) -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    read_exact(r, &mut buf)?;
    Ok(buf)
}

/// Walks JPEG segments up to the frame header, which holds the size. Keeps
/// the first EXIF segment on the way. Segment bodies are skipped by seeking,
/// so a big file costs little.
/// The frame size, and the EXIF segment if one came before it.
type JpegScan = ((u32, u32), Option<Vec<u8>>);

fn jpeg_scan<R: Read + Seek>(r: &mut R, budget: &Budget) -> Result<JpegScan> {
    r.seek(SeekFrom::Start(2))?;
    let mut ticker = Ticker::new(budget, 256);
    let mut exif = None;
    loop {
        ticker.tick()?;
        let [first] = read_array::<1, _>(r)?;
        if first != 0xFF {
            return Err(DocError::Corrupt("jpeg marker"));
        }
        let [mut marker] = read_array::<1, _>(r)?;
        while marker == 0xFF {
            ticker.tick()?;
            [marker] = read_array::<1, _>(r)?;
        }
        match marker {
            // Markers without a length.
            0x01 | 0xD0..=0xD8 => continue,
            // Image data or the end before any frame header: no size.
            0xD9 | 0xDA => return Err(DocError::Corrupt("jpeg without size")),
            _ => {}
        }
        let len = u16::from_be_bytes(read_array::<2, _>(r)?);
        let body = len.checked_sub(2).ok_or(DocError::Corrupt("jpeg segment"))?;
        // Frame headers (SOF0-SOF15, except DHT, JPG and DAC).
        if (0xC0..=0xCF).contains(&marker) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let [_precision, h1, h2, w1, w2] = read_array::<5, _>(r)?;
            let height = u32::from(u16::from_be_bytes([h1, h2]));
            let width = u32::from(u16::from_be_bytes([w1, w2]));
            return Ok(((width, height), exif));
        }
        if marker == 0xE1 && exif.is_none() {
            let mut segment = vec![0u8; usize::from(body)];
            read_exact(r, &mut segment)?;
            if segment.starts_with(b"Exif\0\0") {
                exif = Some(segment);
            }
            continue;
        }
        r.seek(SeekFrom::Current(i64::from(body)))?;
    }
}

#[derive(Default)]
struct Exif {
    info: DocInfo,
    orientation: Option<u16>,
}

struct Entry {
    tag: u16,
    kind: u16,
    count: u32,
    /// Position of the 4-byte value field: the value itself if it fits, else an offset.
    field: usize,
}

/// A TIFF structure (the body of an EXIF segment), read with bounds checks.
struct Tiff<'a> {
    data: &'a [u8],
    little_endian: bool,
}

impl<'a> Tiff<'a> {
    fn u16(&self, at: usize) -> Option<u16> {
        let b = bytes::<2>(self.data, at)?;
        Some(if self.little_endian { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) })
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let b = bytes::<4>(self.data, at)?;
        Some(if self.little_endian { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) })
    }

    /// The entries of the directory at `at`. Only the directories asked for are
    /// read, so a directory that points back at itself can't cause a loop.
    fn entries(&self, at: usize) -> Vec<Entry> {
        let Some(count) = self.u16(at) else { return Vec::new() };
        (0..usize::from(count).min(limits::MAX_EXIF_ENTRIES))
            .filter_map(|i| {
                let e = at.checked_add(2)?.checked_add(i.checked_mul(12)?)?;
                Some(Entry { tag: self.u16(e)?, kind: self.u16(e + 2)?, count: self.u32(e + 4)?, field: e + 8 })
            })
            .collect()
    }

    /// Where an entry's data starts, after checking all of it is inside the segment.
    fn start(&self, e: &Entry, unit: usize) -> Option<usize> {
        let len = usize::try_from(e.count).ok()?.checked_mul(unit)?;
        let start = if len <= 4 { e.field } else { usize::try_from(self.u32(e.field)?).ok()? };
        self.data.get(start..start.checked_add(len)?)?;
        Some(start)
    }

    fn text(&self, e: &Entry) -> Option<String> {
        if e.kind != 2 {
            return None;
        }
        let start = self.start(e, 1)?;
        let raw = self.data.get(start..start + usize::try_from(e.count).ok()?)?;
        let raw = raw.split(|&b| b == 0).next()?;
        let s = String::from_utf8_lossy(raw).trim().to_owned();
        (!s.is_empty()).then(|| clip(&s, 200))
    }

    fn number(&self, e: &Entry) -> Option<u32> {
        match e.kind {
            3 => self.u16(e.field).map(u32::from),
            4 => self.u32(e.field),
            _ => None,
        }
    }

    /// Degrees, minutes and seconds (three fractions) as decimal degrees.
    fn degrees(&self, e: &Entry) -> Option<f64> {
        if e.kind != 5 || e.count != 3 {
            return None;
        }
        let start = self.start(e, 8)?;
        let mut parts = [0f64; 3];
        for (i, part) in parts.iter_mut().enumerate() {
            let at = start + i * 8;
            let (num, den) = (self.u32(at)?, self.u32(at + 4)?);
            if den == 0 {
                return None;
            }
            *part = f64::from(num) / f64::from(den);
        }
        let [d, m, s] = parts;
        Some(d + m / 60.0 + s / 3600.0)
    }
}

fn offset(n: Option<u32>) -> Option<usize> {
    n.and_then(|n| usize::try_from(n).ok())
}

/// Reads the facts worth showing from an EXIF segment ("Exif\0\0" + TIFF).
/// Anything malformed is skipped: EXIF is extra information, never required.
fn read_exif(segment: &[u8]) -> Exif {
    let mut out = Exif::default();
    let Some(data) = segment.get(6..) else { return out };
    let little_endian = match data.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return out,
    };
    let t = Tiff { data, little_endian };
    if t.u16(2) != Some(42) {
        return out;
    }
    let Some(ifd0) = offset(t.u32(4)) else { return out };

    let (mut make, mut model, mut exif_ifd, mut gps_ifd) = (None, None, None, None);
    for e in t.entries(ifd0) {
        match e.tag {
            0x010F => make = t.text(&e),
            0x0110 => model = t.text(&e),
            0x0112 => out.orientation = t.number(&e).and_then(|n| u16::try_from(n).ok()),
            0x0131 => out.info.application = t.text(&e),
            0x0132 => out.info.modified = t.text(&e).and_then(|s| exif_date(&s)),
            0x8769 => exif_ifd = offset(t.number(&e)),
            0x8825 => gps_ifd = offset(t.number(&e)),
            _ => {}
        }
    }
    out.info.camera = camera_name(make, model);
    if let Some(at) = exif_ifd {
        for e in t.entries(at) {
            if e.tag == 0x9003 {
                out.info.taken = t.text(&e).and_then(|s| exif_date(&s));
            }
        }
    }
    out.info.location = gps_ifd.and_then(|at| gps(&t, at));
    out
}

/// "Apple" + "iPhone 13" → "Apple iPhone 13"; "Pixelcam" + "Pixelcam P7" → "Pixelcam P7".
fn camera_name(make: Option<String>, model: Option<String>) -> Option<String> {
    match (make, model) {
        (Some(make), Some(model)) if model.to_lowercase().starts_with(&make.to_lowercase()) => Some(model),
        (Some(make), Some(model)) => Some(format!("{make} {model}")),
        (make, model) => make.or(model),
    }
}

/// "2026:11:13 15:02:11" → "2026-11-13T15:02:11" (local time, as the camera wrote it).
fn exif_date(s: &str) -> Option<String> {
    let (date, time) = s.trim().split_once(' ')?;
    let date = date.replace(':', "-");
    let shape_ok = |v: &str, sep: char| {
        v.len() == if sep == '-' { 10 } else { 8 } && v.chars().all(|c| c.is_ascii_digit() || c == sep)
    };
    if !shape_ok(&date, '-') || !shape_ok(time, ':') || date.starts_with("0000") {
        return None;
    }
    Some(format!("{date}T{time}"))
}

fn gps(t: &Tiff, at: usize) -> Option<Location> {
    let (mut lat_ref, mut lat, mut lon_ref, mut lon) = (None, None, None, None);
    for e in t.entries(at) {
        match e.tag {
            1 => lat_ref = t.text(&e),
            2 => lat = t.degrees(&e),
            3 => lon_ref = t.text(&e),
            4 => lon = t.degrees(&e),
            _ => {}
        }
    }
    let mut latitude = lat?;
    let mut longitude = lon?;
    if lat_ref.as_deref() == Some("S") {
        latitude = -latitude;
    }
    if lon_ref.as_deref() == Some("W") {
        longitude = -longitude;
    }
    let real = latitude.is_finite() && longitude.is_finite() && latitude.abs() <= 90.0 && longitude.abs() <= 180.0;
    // 0, 0 is what some cameras write when they had no fix.
    let blank = latitude.abs() < 1e-9 && longitude.abs() < 1e-9;
    (real && !blank).then_some(Location { latitude, longitude })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_and_camera_names() {
        assert_eq!(exif_date("2026:11:13 15:02:11").as_deref(), Some("2026-11-13T15:02:11"));
        assert_eq!(exif_date("0000:00:00 00:00:00"), None);
        assert_eq!(exif_date("yesterday"), None);
        assert_eq!(camera_name(Some("Apple".into()), Some("iPhone 13".into())).as_deref(), Some("Apple iPhone 13"));
        assert_eq!(camera_name(Some("Pixelcam".into()), Some("Pixelcam P7".into())).as_deref(), Some("Pixelcam P7"));
    }

    #[test]
    fn webp_and_gif_headers() {
        let mut vp8l = b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2F".to_vec();
        // width 400, height 300 → width-1 = 399, height-1 = 299
        let bits: u32 = 399 | (299 << 14);
        vp8l.extend_from_slice(&bits.to_le_bytes());
        assert_eq!(webp_size(&vp8l).ok(), Some((400, 300)));
        assert_eq!(gif_size(b"GIF89a\x40\x01\xF0\x00").ok(), Some((320, 240)));
        assert!(webp_size(b"RIFF\0\0\0\0WEBPXXXX").is_err());
    }

    #[test]
    fn exif_that_points_outside_itself_is_ignored() {
        // Little-endian TIFF whose first directory offset is far past the end.
        let seg = b"Exif\0\0II\x2A\0\xFF\xFF\xFF\x7F";
        let out = read_exif(seg);
        assert!(out.info.is_empty() && out.orientation.is_none());
    }
}
