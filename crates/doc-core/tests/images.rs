//! Pictures: size and EXIF from a real photo, and hostile headers.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::fs::{self, File};
use std::path::PathBuf;

use doc_core::{Document, OpenResult, open_path, read_image};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

fn temp(name: &str, bytes: &[u8]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doc-core-images-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

fn size_of(r: &OpenResult) -> (u32, u32) {
    match r.document {
        Document::Image { width, height } => (width, height),
        ref other => panic!("not an image: {other:?}"),
    }
}

fn err_code(name: &str, bytes: &[u8]) -> &'static str {
    match open_path(&temp(name, bytes)) {
        Ok(r) => panic!("{name} should fail, opened as {}", r.format),
        Err(e) => e.code(),
    }
}

fn png_header(width: u32, height: u32) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&[8, 2, 0, 0, 0, 0, 0, 0, 0]);
    b
}

/// SOI, then an EXIF segment with only an orientation, then a frame header.
fn jpeg_with_orientation(orientation: u16, width: u16, height: u16) -> Vec<u8> {
    let mut tiff = b"II\x2A\0\x08\0\0\0".to_vec();
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x0112u16.to_le_bytes());
    tiff.extend_from_slice(&3u16.to_le_bytes());
    tiff.extend_from_slice(&1u32.to_le_bytes());
    tiff.extend_from_slice(&orientation.to_le_bytes());
    tiff.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
    let mut body = b"Exif\0\0".to_vec();
    body.extend_from_slice(&tiff);
    let mut b = vec![0xFF, 0xD8, 0xFF, 0xE1];
    b.extend_from_slice(&u16::try_from(body.len() + 2).unwrap().to_be_bytes());
    b.extend_from_slice(&body);
    b.extend_from_slice(&[0xFF, 0xC0, 0, 11, 8]);
    b.extend_from_slice(&height.to_be_bytes());
    b.extend_from_slice(&width.to_be_bytes());
    b.extend_from_slice(&[1, 1, 0x11, 0, 0xFF, 0xD9]);
    b
}

#[test]
fn photo_size_camera_time_and_location() {
    let r = open_path(&fixture("photo.jpg")).unwrap();
    assert_eq!(r.format, "jpg");
    assert_eq!(size_of(&r), (1200, 800));
    let info = r.info.unwrap();
    assert_eq!(info.camera.as_deref(), Some("Pixelcam P7"));
    assert_eq!(info.taken.as_deref(), Some("2026-11-13T15:02:11"));
    let loc = info.location.unwrap();
    assert!((loc.latitude - 3.2379).abs() < 1e-3 && (loc.longitude - 101.684).abs() < 1e-3);
    // The viewer gets the same bytes, after the same checks.
    let bytes = read_image(File::open(fixture("photo.jpg")).unwrap()).unwrap();
    assert_eq!(bytes.len() as u64, r.size);
}

#[test]
fn turned_photo_reports_its_displayed_size() {
    let r = open_path(&temp("turned.jpg", &jpeg_with_orientation(6, 4000, 3000))).unwrap();
    assert_eq!(size_of(&r), (3000, 4000));
    let r = open_path(&temp("upright.jpg", &jpeg_with_orientation(1, 4000, 3000))).unwrap();
    assert_eq!(size_of(&r), (4000, 3000));
}

#[test]
fn png_size_and_a_picture_bomb() {
    let r = open_path(&temp("ok.png", &png_header(1080, 2400))).unwrap();
    assert_eq!(size_of(&r), (1080, 2400));
    // A few bytes claiming a 100,000 x 100,000 picture (40 GB once decoded).
    assert_eq!(err_code("bomb.png", &png_header(100_000, 100_000)), "too_large");
    assert_eq!(err_code("wide.png", &png_header(40_000, 10)), "too_large");
    // The viewer refuses it too, not just the first open.
    let bomb = temp("bomb2.png", &png_header(100_000, 100_000));
    assert_eq!(read_image(File::open(bomb).unwrap()).unwrap_err().code(), "too_large");
}

#[test]
fn broken_jpegs_are_refused() {
    // Image data before any frame header: no size to check.
    assert_eq!(err_code("nosize.jpg", &[0xFF, 0xD8, 0xFF, 0xDA, 0, 2, 0xFF, 0xD9]), "corrupt");
    // Cut off in the middle of a segment.
    let photo = fs::read(fixture("photo.jpg")).unwrap();
    assert_eq!(err_code("cut.jpg", &photo[..40]), "corrupt");
    // A segment length smaller than its own length field.
    assert_eq!(err_code("badlen.jpg", &[0xFF, 0xD8, 0xFF, 0xE0, 0, 1]), "corrupt");
    // Endless fill bytes stop at the end of the file.
    let mut fill = vec![0xFF, 0xD8, 0xFF];
    fill.extend(std::iter::repeat_n(0xFF, 100_000));
    assert_eq!(err_code("fill.jpg", &fill), "corrupt");
}

#[test]
fn zero_sized_gif_and_mismatched_name() {
    assert_eq!(err_code("zero.gif", b"GIF89a\0\0\0\0\0\0\0;"), "corrupt");
    // A photo named .pdf opens as a picture, with a notice.
    let photo = fs::read(fixture("photo.jpg")).unwrap();
    let r = open_path(&temp("scan.pdf", &photo)).unwrap();
    assert_eq!(r.format, "jpg");
    assert_eq!(r.extension_mismatch.unwrap().claimed, "pdf");
}
