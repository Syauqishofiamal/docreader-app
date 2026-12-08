//! doc-core: opens untrusted documents safely and returns a plain data model.
//!
//! Every file is treated as hostile:
//! - format is detected from content, not the name;
//! - size, zip and grid limits are checked before any parser runs;
//! - parsing runs on a worker thread with a deadline, and a panic there
//!   becomes an error instead of a crash;
//! - macros and scripts are never read or run, and nothing is fetched;
//! - errors never contain document text.

#![forbid(unsafe_code)]

mod budget;
mod detect;
mod error;
pub mod limits;
mod model;
mod readers;
mod xml;
mod zipguard;

use std::fs::File;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub use budget::Budget;
pub use detect::Format;
pub use error::{DocError, Result};
pub use model::*;

use detect::Sniff;
use readers::{csv, docx, epub, image, odt, pptx, prescan, rtf, sheets, text};

/// Opens a file by path. The display name is the file name.
pub fn open_path(path: &Path) -> Result<OpenResult> {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    open_file(File::open(path)?, &name)
}

/// Opens an already-open file (e.g. from the Android file picker).
/// `name` is only used for display and as a hint between kinds of text.
pub fn open_file(file: File, name: &str) -> Result<OpenResult> {
    open_file_with_timeout(file, name, limits::PARSE_TIMEOUT)
}

pub fn open_file_with_timeout(file: File, name: &str, timeout: Duration) -> Result<OpenResult> {
    let name = clip(name, limits::MAX_NAME_CHARS);
    run_guarded(timeout, move |budget| parse(file, &name, budget))
}

/// Reads a PDF for the viewer after the same size and type checks.
pub fn read_pdf(file: File) -> Result<Vec<u8>> {
    run_guarded(limits::PARSE_TIMEOUT, move |budget| {
        let mut file = file;
        let size = file.metadata()?.len();
        if size > limits::MAX_PDF_BYTES {
            return Err(DocError::TooLarge("pdf"));
        }
        let head = read_head(&mut file)?;
        if detect::sniff(&head) != Sniff::Pdf {
            return Err(DocError::Unsupported("not a pdf"));
        }
        read_whole(file, size, limits::MAX_PDF_BYTES, budget)
    })
}

/// Reads a picture for the viewer after the same size, type and picture-size
/// checks. The file is checked again here because it is opened again: what the
/// viewer gets must itself have passed the checks.
pub fn read_image(file: File) -> Result<Vec<u8>> {
    run_guarded(limits::PARSE_TIMEOUT, move |budget| {
        let mut file = file;
        let size = file.metadata()?.len();
        if size > limits::MAX_IMAGE_BYTES {
            return Err(DocError::TooLarge("picture"));
        }
        let head = read_head(&mut file)?;
        let Sniff::Image(format) = detect::sniff(&head) else {
            return Err(DocError::Unsupported("not a picture"));
        };
        image::read(&mut BufReader::new(&mut file), format, &head, budget)?;
        file.seek(SeekFrom::Start(0))?;
        read_whole(file, size, limits::MAX_IMAGE_BYTES, budget)
    })
}

/// Reads one picture stored inside a document (Word, PowerPoint, OpenDocument
/// text or e-book) for the viewer, by its name inside the file as the
/// document model gives it. The file is checked again here because it is
/// opened again, and only pictures come out: the entry must itself be a JPEG,
/// PNG, WebP or GIF within the picture limits.
pub fn read_part_picture(file: File, name: &str) -> Result<Vec<u8>> {
    let name = name.to_owned();
    run_guarded(limits::PARSE_TIMEOUT, move |budget| {
        let safe_name = !name.is_empty()
            && name.len() <= 1024
            && !name.starts_with('/')
            && !name.contains('\\')
            && !name.split('/').any(|seg| seg == "..");
        if !safe_name {
            return Err(DocError::Unsupported("picture name"));
        }
        let mut file = file;
        if file.metadata()?.len() > limits::MAX_FILE_BYTES {
            return Err(DocError::TooLarge("file"));
        }
        if detect::sniff(&read_head(&mut file)?) != Sniff::Zip {
            return Err(DocError::Unsupported("no pictures in this file"));
        }
        let mut zip = zipguard::open(BufReader::new(file))?;
        if zip.len() > limits::MAX_ZIP_ENTRIES {
            return Err(DocError::TooLarge("zip entries"));
        }
        if !matches!(zipguard::classify(&mut zip)?, Format::Docx | Format::Pptx | Format::Odt | Format::Epub) {
            return Err(DocError::Unsupported("no pictures in this file"));
        }
        // read_entry stops at the limit, so a bomb entry can't expand past it.
        let bytes = zipguard::read_entry(&mut zip, &name, limits::MAX_IMAGE_BYTES)?.ok_or(DocError::Corrupt("picture missing"))?;
        let head = bytes.get(..bytes.len().min(limits::SNIFF_BYTES)).unwrap_or_default();
        let Sniff::Image(format) = detect::sniff(head) else {
            return Err(DocError::Unsupported("not a picture"));
        };
        image::read(&mut Cursor::new(&bytes), format, head, budget)?;
        Ok(bytes)
    })
}

/// Reads a whole file, never more than `limit` bytes.
fn read_whole(file: File, size: u64, limit: u64, budget: &Budget) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(usize::try_from(size.min(limit)).unwrap_or(0));
    let mut limited = file.take(limit + 1);
    let mut buf = vec![0u8; 1024 * 1024];
    loop {
        budget.check()?;
        let n = limited.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.extend_from_slice(buf.get(..n).unwrap_or_default());
    }
    if out.len() as u64 > limit {
        return Err(DocError::TooLarge("file"));
    }
    Ok(out)
}

/// Runs `f` on a worker thread with a deadline. Panics become `Internal`.
fn run_guarded<T, F>(timeout: Duration, f: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce(&Budget) -> Result<T> + Send + 'static,
{
    let budget = Budget::new(timeout);
    let worker_budget = budget.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("doc-parse".into())
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| f(&worker_budget))).unwrap_or(Err(DocError::Internal));
            let _ = tx.send(result);
        })
        .map_err(|_| DocError::Internal)?;
    match rx.recv_timeout(timeout + Duration::from_secs(1)) {
        Ok(result) => result,
        Err(mpsc::RecvTimeoutError::Timeout) => {
            budget.cancel();
            Err(DocError::Timeout)
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => Err(DocError::Internal),
    }
}

fn read_head(file: &mut File) -> Result<Vec<u8>> {
    let mut head = Vec::with_capacity(limits::SNIFF_BYTES);
    file.by_ref().take(limits::SNIFF_BYTES as u64).read_to_end(&mut head)?;
    file.seek(SeekFrom::Start(0))?;
    Ok(head)
}

fn check_size(size: u64, format: Format) -> Result<()> {
    if size > format.size_limit() {
        return Err(DocError::TooLarge("file"));
    }
    Ok(())
}

fn ooxml_info<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, budget: &Budget) -> Result<DocInfo> {
    let mut info = DocInfo::default();
    for part in ["docProps/core.xml", "docProps/app.xml"] {
        if let Some(x) = zipguard::read_entry(zip, part, 1024 * 1024)? {
            xml::props::read_core(&x, &mut info, budget)?;
        }
    }
    Ok(info)
}

fn into_file(zip: zip::ZipArchive<BufReader<File>>) -> Result<File> {
    let mut file = zip.into_inner().into_inner();
    file.seek(SeekFrom::Start(0))?;
    Ok(file)
}

fn parse(mut file: File, name: &str, budget: &Budget) -> Result<OpenResult> {
    let size = file.metadata()?.len();
    if size > limits::MAX_STREAMED_FILE_BYTES {
        return Err(DocError::TooLarge("file"));
    }
    let head = read_head(&mut file)?;
    let ext = detect::extension(name);
    if size == 0 && ext.as_deref().and_then(detect::claimed_family).is_some_and(|f| f != detect::Family::Text) {
        return Err(DocError::Corrupt("empty file"));
    }

    let (format, document, mut info) = match detect::sniff(&head) {
        Sniff::Image(format) => {
            check_size(size, format)?;
            let out = image::read(&mut BufReader::new(&mut file), format, &head, budget)?;
            (format, Document::Image { width: out.width, height: out.height }, out.info)
        }
        Sniff::Pdf => {
            check_size(size, Format::Pdf)?;
            (Format::Pdf, Document::Pages { page_count: None }, DocInfo::default())
        }
        Sniff::Zip => {
            check_size(size, Format::Xlsx)?;
            let mut zip = zipguard::open(BufReader::new(file))?;
            zipguard::verify(&mut zip, budget)?;
            let format = zipguard::classify(&mut zip)?;
            match format {
                Format::Docx => {
                    let out = docx::read(&mut zip, budget)?;
                    (format, out.document, out.info)
                }
                Format::Pptx => {
                    let out = pptx::read(&mut zip, budget)?;
                    let mut info = ooxml_info(&mut zip, budget)?;
                    info.speaker_notes = out.info.speaker_notes;
                    info.hidden_slides = out.info.hidden_slides;
                    (format, out.document, info)
                }
                Format::Odt => {
                    let out = odt::read(&mut zip, budget)?;
                    (format, out.document, out.info)
                }
                Format::Epub => {
                    let out = epub::read(&mut zip, budget)?;
                    (format, out.document, out.info)
                }
                Format::Ods => {
                    prescan::check_ods(&mut zip, budget)?;
                    let out = sheets::read_ods(into_file(zip)?, budget)?;
                    (format, out.document, DocInfo { hidden_sheets: out.hidden_sheets, ..DocInfo::default() })
                }
                Format::Xlsb => {
                    prescan::check_xlsb(&mut zip, budget)?;
                    let mut info = ooxml_info(&mut zip, budget)?;
                    let out = sheets::read_xlsb(into_file(zip)?, budget)?;
                    info.hidden_sheets = out.hidden_sheets;
                    (format, out.document, info)
                }
                _ => {
                    let mut info = ooxml_info(&mut zip, budget)?;
                    let out = sheets::read_xlsx(into_file(zip)?, budget)?;
                    info.hidden_sheets = out.hidden_sheets;
                    (format, out.document, info)
                }
            }
        }
        Sniff::Ole => {
            check_size(size, Format::Xls)?;
            if let Err(e) = prescan::check_xls(BufReader::new(&mut file), budget) {
                // A container the library can't open may still be a password-protected
                // Office file or an old .doc/.ppt: say which, rather than "damaged".
                if matches!(e, DocError::Corrupt(_)) {
                    file.seek(SeekFrom::Start(0))?;
                    if let Some(better) = prescan::ole_by_names(BufReader::new(&mut file), budget)? {
                        return Err(better);
                    }
                }
                return Err(e);
            }
            file.seek(SeekFrom::Start(0))?;
            let out = sheets::read_xls(file, budget)?;
            (Format::Xls, out.document, DocInfo { hidden_sheets: out.hidden_sheets, ..DocInfo::default() })
        }
        Sniff::Rtf => {
            check_size(size, Format::Rtf)?;
            let out = rtf::read(BufReader::new(file), budget)?;
            (Format::Rtf, out.document, out.info)
        }
        Sniff::Text => {
            let format = detect::text_kind(ext.as_deref(), &head);
            check_size(size, format)?;
            let stem = name.rsplit_once('.').map_or(name, |(s, _)| s);
            let document = match format {
                Format::Csv => csv::read(BufReader::new(file), b',', stem, budget)?,
                Format::Tsv => csv::read(BufReader::new(file), b'\t', stem, budget)?,
                _ => text::read(BufReader::new(file), format, budget)?,
            };
            (format, document, DocInfo::default())
        }
        Sniff::Binary => return Err(DocError::Unsupported("binary file")),
    };

    if let Some(t) = info.title.as_mut() {
        *t = clip(t, limits::MAX_INFO_CHARS);
    }
    let extension_mismatch = ext.and_then(|claimed| {
        let family = detect::claimed_family(&claimed)?;
        (family != format.family())
            .then(|| ExtensionMismatch { claimed, actual: format.ext(), actual_label: format.label() })
    });
    Ok(OpenResult {
        name: name.to_owned(),
        size,
        format: format.ext(),
        format_label: format.label(),
        extension_mismatch,
        document,
        info: (!info.is_empty()).then_some(info),
    })
}
