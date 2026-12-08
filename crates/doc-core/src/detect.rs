//! Format detection by content (magic bytes and container structure).
//! The file extension is only used to pick between kinds of plain text
//! and to tell the user when the name doesn't match the content.

use crate::limits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Xlsx,
    Xlsm,
    Xlsb,
    Xls,
    Ods,
    Csv,
    Tsv,
    Docx,
    Odt,
    Rtf,
    Pptx,
    Epub,
    Pdf,
    Markdown,
    Json,
    Xml,
    Text,
    Jpeg,
    Png,
    Webp,
    Gif,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Sheet,
    Word,
    Slides,
    Book,
    Pdf,
    Text,
    Image,
}

impl Format {
    pub fn ext(self) -> &'static str {
        match self {
            Format::Xlsx => "xlsx",
            Format::Xlsm => "xlsm",
            Format::Xlsb => "xlsb",
            Format::Xls => "xls",
            Format::Ods => "ods",
            Format::Csv => "csv",
            Format::Tsv => "tsv",
            Format::Docx => "docx",
            Format::Odt => "odt",
            Format::Rtf => "rtf",
            Format::Pptx => "pptx",
            Format::Epub => "epub",
            Format::Pdf => "pdf",
            Format::Markdown => "md",
            Format::Json => "json",
            Format::Xml => "xml",
            Format::Text => "txt",
            Format::Jpeg => "jpg",
            Format::Png => "png",
            Format::Webp => "webp",
            Format::Gif => "gif",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Xlsx => "Excel workbook",
            Format::Xlsm => "Excel workbook with macros",
            Format::Xlsb => "Excel binary workbook",
            Format::Xls => "Excel 97-2003 workbook",
            Format::Ods => "OpenDocument spreadsheet",
            Format::Csv => "CSV table",
            Format::Tsv => "Tab-separated table",
            Format::Docx => "Word document",
            Format::Odt => "OpenDocument text",
            Format::Rtf => "Rich Text document",
            Format::Pptx => "PowerPoint presentation",
            Format::Epub => "EPUB e-book",
            Format::Pdf => "PDF document",
            Format::Markdown => "Markdown",
            Format::Json => "JSON",
            Format::Xml => "XML",
            Format::Text => "Plain text",
            Format::Jpeg => "JPEG picture",
            Format::Png => "PNG picture",
            Format::Webp => "WebP picture",
            Format::Gif => "GIF picture",
        }
    }

    pub fn family(self) -> Family {
        match self {
            Format::Xlsx | Format::Xlsm | Format::Xlsb | Format::Xls | Format::Ods | Format::Csv | Format::Tsv => Family::Sheet,
            Format::Docx | Format::Odt | Format::Rtf => Family::Word,
            Format::Pptx => Family::Slides,
            Format::Epub => Family::Book,
            Format::Pdf => Family::Pdf,
            Format::Markdown | Format::Json | Format::Xml | Format::Text => Family::Text,
            Format::Jpeg | Format::Png | Format::Webp | Format::Gif => Family::Image,
        }
    }

    /// Largest file accepted for this format.
    pub fn size_limit(self) -> u64 {
        match self {
            Format::Csv | Format::Tsv | Format::Text | Format::Markdown | Format::Json | Format::Xml => {
                limits::MAX_STREAMED_FILE_BYTES
            }
            Format::Pdf => limits::MAX_PDF_BYTES,
            Format::Jpeg | Format::Png | Format::Webp | Format::Gif => limits::MAX_IMAGE_BYTES,
            _ => limits::MAX_FILE_BYTES,
        }
    }

    pub fn is_zip(self) -> bool {
        matches!(
            self,
            Format::Xlsx | Format::Xlsm | Format::Xlsb | Format::Ods | Format::Docx | Format::Odt | Format::Pptx | Format::Epub
        )
    }
}

/// First-pass result from the leading bytes.
#[derive(Debug, PartialEq, Eq)]
pub enum Sniff {
    Image(Format),
    Pdf,
    Zip,
    Ole,
    Rtf,
    Text,
    Binary,
}

pub fn sniff(head: &[u8]) -> Sniff {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Sniff::Image(Format::Jpeg);
    }
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Sniff::Image(Format::Png);
    }
    if head.starts_with(b"GIF87a") || head.starts_with(b"GIF89a") {
        return Sniff::Image(Format::Gif);
    }
    if head.starts_with(b"RIFF") && head.get(8..12) == Some(&b"WEBP"[..]) {
        return Sniff::Image(Format::Webp);
    }
    if head.starts_with(b"PK\x03\x04") {
        return Sniff::Zip;
    }
    if head.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        return Sniff::Ole;
    }
    // PDF readers accept the header anywhere in the first 1 KB.
    let pdf_window = head.get(..head.len().min(1024)).unwrap_or_default();
    if pdf_window.windows(5).any(|w| w == b"%PDF-") {
        return Sniff::Pdf;
    }
    if head.starts_with(b"{\\rtf") {
        return Sniff::Rtf;
    }
    if head.is_empty() {
        return Sniff::Text;
    }
    // UTF-16 text has NUL bytes; it is not supported yet.
    if head.contains(&0) {
        return Sniff::Binary;
    }
    Sniff::Text
}

/// Lower-cased extension of a file name, if any.
pub fn extension(name: &str) -> Option<String> {
    let (stem, ext) = name.rsplit_once('.')?;
    if stem.is_empty() || ext.is_empty() || ext.len() > 8 {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

/// Picks the kind of text from the extension, then from the content.
pub fn text_kind(ext: Option<&str>, head: &[u8]) -> Format {
    match ext {
        Some("csv") => return Format::Csv,
        Some("tsv" | "tab") => return Format::Tsv,
        Some("md" | "markdown" | "mdown" | "mkd") => return Format::Markdown,
        Some("json" | "geojson") => return Format::Json,
        Some("xml" | "svg" | "plist") => return Format::Xml,
        Some("txt" | "text" | "log") => return Format::Text,
        _ => {}
    }
    let body = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    match body.iter().find(|b| !b.is_ascii_whitespace()) {
        Some(b'{' | b'[') => Format::Json,
        Some(b'<') => Format::Xml,
        _ => Format::Text,
    }
}

/// Family the extension promises, for the "named .pdf but really ..." notice.
pub fn claimed_family(ext: &str) -> Option<Family> {
    Some(match ext {
        "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" | "csv" | "tsv" => Family::Sheet,
        "docx" | "doc" | "odt" | "rtf" | "wps" => Family::Word,
        "pptx" | "ppsx" | "ppt" | "odp" => Family::Slides,
        "epub" => Family::Book,
        "pdf" => Family::Pdf,
        "txt" | "md" | "markdown" | "json" | "xml" | "log" => Family::Text,
        "jpg" | "jpeg" | "jfif" | "png" | "webp" | "gif" => Family::Image,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffs_magic_bytes() {
        assert_eq!(sniff(b"PK\x03\x04rest"), Sniff::Zip);
        assert_eq!(sniff(b"%PDF-1.7\n"), Sniff::Pdf);
        assert_eq!(sniff(b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1...."), Sniff::Ole);
        assert_eq!(sniff(b"hello"), Sniff::Text);
        assert_eq!(sniff(b"MZ\x90\x00\x03\x00"), Sniff::Binary);
        assert_eq!(sniff(b"\xFF\xD8\xFF\xE0"), Sniff::Image(Format::Jpeg));
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n\x00\x00"), Sniff::Image(Format::Png));
        assert_eq!(sniff(b"RIFF\x00\x00\x00\x00WEBPVP8 "), Sniff::Image(Format::Webp));
        assert_eq!(sniff(b"GIF89a\x01\x00"), Sniff::Image(Format::Gif));
        assert_eq!(sniff(b"{\\rtf1\\ansi hello}"), Sniff::Rtf);
    }

    #[test]
    fn extension_is_only_a_hint() {
        assert_eq!(extension("Report.DOCX").as_deref(), Some("docx"));
        assert_eq!(extension(".bashrc"), None);
        assert_eq!(text_kind(None, b"  {\"a\":1}"), Format::Json);
        assert_eq!(text_kind(Some("csv"), b"a,b"), Format::Csv);
    }
}
