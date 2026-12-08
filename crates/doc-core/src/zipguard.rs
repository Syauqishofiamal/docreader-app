//! Zip bomb defence and container classification for zip-based formats.

use std::io::{Read, Seek};

use zip::ZipArchive;
use zip::result::ZipError;

use crate::budget::Budget;
use crate::detect::Format;
use crate::error::{DocError, Result};
use crate::limits;

pub fn map_zip_err(e: ZipError) -> DocError {
    match e {
        ZipError::Io(io) => DocError::from(io),
        ZipError::UnsupportedArchive(msg) if msg.to_ascii_lowercase().contains("password") => DocError::Encrypted,
        ZipError::UnsupportedArchive(_) => DocError::Unsupported("zip feature"),
        _ => DocError::Corrupt("zip"),
    }
}

pub fn open<R: Read + Seek>(reader: R) -> Result<ZipArchive<R>> {
    ZipArchive::new(reader).map_err(map_zip_err)
}

/// Checks the archive before any parser touches it:
/// entry count, declared sizes and ratios, then the real decompressed size of
/// every entry (a header can lie, so each entry is streamed and counted).
pub fn verify<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<()> {
    if zip.len() > limits::MAX_ZIP_ENTRIES {
        return Err(DocError::TooLarge("zip entries"));
    }
    let mut declared_total: u64 = 0;
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(map_zip_err)?;
        if entry.encrypted() {
            return Err(DocError::Encrypted);
        }
        let size = entry.size();
        let compressed = entry.compressed_size();
        declared_total = declared_total.saturating_add(size);
        if declared_total > limits::MAX_ZIP_UNCOMPRESSED_BYTES {
            return Err(DocError::TooLarge("zip uncompressed size"));
        }
        if size > 0 && compressed == 0 {
            return Err(DocError::Corrupt("zip sizes"));
        }
        // Small entries compress very well legitimately; check the ratio only
        // once an entry is big enough to matter.
        if size > 1024 * 1024 && size / compressed.max(1) > limits::MAX_ZIP_RATIO {
            return Err(DocError::TooLarge("zip compression ratio"));
        }
    }

    let mut actual_total: u64 = 0;
    let mut buf = vec![0u8; 64 * 1024];
    for i in 0..zip.len() {
        budget.check()?;
        let mut entry = zip.by_index(i).map_err(map_zip_err)?;
        let declared = entry.size();
        let mut seen: u64 = 0;
        loop {
            let n = entry.read(&mut buf).map_err(|_| DocError::Corrupt("zip entry"))?;
            if n == 0 {
                break;
            }
            seen = seen.saturating_add(n as u64);
            actual_total = actual_total.saturating_add(n as u64);
            if seen > declared {
                return Err(DocError::Corrupt("zip entry larger than declared"));
            }
            if actual_total > limits::MAX_ZIP_UNCOMPRESSED_BYTES {
                return Err(DocError::TooLarge("zip uncompressed size"));
            }
            budget.check()?;
        }
        if seen != declared {
            return Err(DocError::Corrupt("zip entry size"));
        }
    }
    Ok(())
}

/// Works out which office format a zip holds.
pub fn classify<R: Read + Seek>(zip: &mut ZipArchive<R>) -> Result<Format> {
    let has = |zip: &ZipArchive<R>, name: &str| zip.index_for_name(name).is_some();
    if has(zip, "word/document.xml") {
        return Ok(Format::Docx);
    }
    if has(zip, "xl/workbook.xml") {
        return Ok(if has(zip, "xl/vbaProject.bin") { Format::Xlsm } else { Format::Xlsx });
    }
    if has(zip, "xl/workbook.bin") {
        return Ok(Format::Xlsb);
    }
    if has(zip, "mimetype") {
        let mime = read_entry(zip, "mimetype", 200)?.unwrap_or_default();
        let mime = String::from_utf8_lossy(&mime);
        let mime = mime.trim();
        match mime {
            "application/vnd.oasis.opendocument.spreadsheet" | "application/vnd.oasis.opendocument.spreadsheet-template" => {
                return Ok(Format::Ods);
            }
            "application/vnd.oasis.opendocument.text" | "application/vnd.oasis.opendocument.text-template" => {
                return Ok(Format::Odt);
            }
            "application/epub+zip" => return Ok(Format::Epub),
            m if m.starts_with("application/vnd.oasis.opendocument") => {
                return Err(DocError::Unsupported("opendocument (not text or spreadsheet)"));
            }
            _ => {}
        }
    }
    if has(zip, "ppt/presentation.xml") {
        return Ok(Format::Pptx);
    }
    // Some e-book tools leave out the mimetype entry.
    if has(zip, "META-INF/container.xml") {
        return Ok(Format::Epub);
    }
    Err(DocError::Unsupported("zip archive"))
}

/// Reads one entry fully, refusing anything over `max` bytes.
pub fn read_entry<R: Read + Seek>(zip: &mut ZipArchive<R>, name: &str, max: u64) -> Result<Option<Vec<u8>>> {
    let entry = match zip.by_name(name) {
        Ok(e) => e,
        Err(ZipError::FileNotFound) => return Ok(None),
        Err(e) => return Err(map_zip_err(e)),
    };
    if entry.size() > max {
        return Err(DocError::TooLarge("zip entry"));
    }
    let mut out = Vec::with_capacity(usize::try_from(entry.size()).unwrap_or(0));
    entry.take(max + 1).read_to_end(&mut out).map_err(|_| DocError::Corrupt("zip entry"))?;
    if out.len() as u64 > max {
        return Err(DocError::TooLarge("zip entry"));
    }
    Ok(Some(out))
}

/// The zip path a relationship or link target names, relative to the part
/// that holds it ("ppt/slides/slide1.xml" + "../media/a.png"). Refuses
/// anything that climbs out of the package, and links with a scheme
/// ("http:", "data:"): nothing outside the package is ever opened.
pub fn resolve_target(part: &str, target: &str) -> Option<String> {
    let target = target.split(['#', '?']).next().unwrap_or_default();
    if target.is_empty() || target.contains(':') || target.contains('\\') {
        return None;
    }
    let mut parts: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => part.rsplit_once('/').map_or_else(Vec::new, |(dir, _)| dir.split('/').collect()),
    };
    for seg in target.trim_start_matches('/').split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Decodes %XX escapes (e-book links are URL-encoded: "Text/Chapter%201.xhtml").
pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let Some(h) = bytes.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(h);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_stay_inside_the_package() {
        assert_eq!(resolve_target("ppt/slides/slide1.xml", "../media/image1.png").as_deref(), Some("ppt/media/image1.png"));
        assert_eq!(resolve_target("OEBPS/Text/c1.xhtml", "../Images/a.jpg#x").as_deref(), Some("OEBPS/Images/a.jpg"));
        assert_eq!(resolve_target("a/b.xml", "/c/d.png").as_deref(), Some("c/d.png"));
        assert_eq!(resolve_target("a/b.xml", "../../../etc/passwd"), None);
        assert_eq!(resolve_target("a/b.xml", "http://example.invalid/x.png"), None);
        assert_eq!(resolve_target("a/b.xml", "data:image/png;base64,AAAA"), None);
        assert_eq!(percent_decode("Chapter%201.xhtml"), "Chapter 1.xhtml");
        assert_eq!(percent_decode("bad%zz%"), "bad%zz%");
    }
}
