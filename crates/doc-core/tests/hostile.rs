//! Hostile input: each case must end in an error or a truncated result,
//! quickly, and never crash the process.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use doc_core::{DocError, Document, OpenResult, limits, open_file, open_file_with_timeout, open_path};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

/// Opens and checks it finished well inside the parse timeout.
fn timed(path: &Path) -> Result<OpenResult, DocError> {
    let start = Instant::now();
    let r = open_path(path);
    assert!(start.elapsed() < limits::PARSE_TIMEOUT, "{path:?} took {:?}", start.elapsed());
    r
}

fn err_code(name: &str) -> &'static str {
    match timed(&fixture(name)) {
        Ok(r) => panic!("{name} should fail, opened as {}", r.format),
        Err(e) => e.code(),
    }
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("doc-core-tests-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

#[test]
fn zip_bomb_is_refused() {
    assert_eq!(err_code("hostile_zip_bomb.xlsx"), "too_large");
}

#[test]
fn zip_that_lies_about_its_size_is_refused() {
    assert_eq!(err_code("hostile_lying_zip.docx"), "corrupt");
}

#[test]
fn truncated_zip() {
    assert_eq!(err_code("hostile_truncated.xlsx"), "corrupt");
}

#[test]
fn random_bytes_named_docx() {
    assert_eq!(err_code("hostile_random.docx"), "unsupported");
}

#[test]
fn program_named_docx() {
    assert_eq!(err_code("hostile_exe.docx"), "unsupported");
}

#[test]
fn zero_byte_files() {
    assert_eq!(err_code("hostile_empty.docx"), "corrupt");
    let p = temp("empty.txt");
    File::create(&p).unwrap();
    let r = timed(&p).unwrap();
    assert!(matches!(r.document, Document::Text { ref content, .. } if content.is_empty()));
}

#[test]
fn wrong_extension_opens_by_content_and_says_so() {
    let r = timed(&fixture("hostile_wrong_ext.pdf")).unwrap();
    assert_eq!(r.format, "xlsx");
    let m = r.extension_mismatch.unwrap();
    assert_eq!((m.claimed.as_str(), m.actual), ("pdf", "xlsx"));
}

#[test]
fn deeply_nested_xml() {
    assert_eq!(err_code("hostile_deep.docx"), "corrupt");
}

#[test]
fn doctype_and_external_entities_are_refused() {
    assert_eq!(err_code("hostile_xxe.docx"), "corrupt");
}

#[test]
fn sparse_xls_grid_is_refused_before_allocation() {
    assert_eq!(err_code("hostile_sparse.xls"), "too_large");
}

#[test]
fn ods_repeat_bomb_is_refused_before_allocation() {
    assert_eq!(err_code("hostile_ods_bomb.ods"), "too_large");
}

#[test]
fn xlsb_record_claiming_huge_length() {
    assert_eq!(err_code("hostile_xlsb_huge_record.xlsb"), "corrupt");
}

#[test]
fn library_panic_becomes_an_error() {
    // calamine indexes a map with the sheet's relationship id; a missing one panics.
    let code = err_code("hostile_xlsb_bad_rel.xlsb");
    assert!(code == "internal" || code == "corrupt", "{code}");
}

#[test]
fn one_huge_cell_is_cut() {
    let p = temp("huge_cell.csv");
    {
        let mut w = BufWriter::new(File::create(&p).unwrap());
        w.write_all(b"a,").unwrap();
        let chunk = vec![b'x'; 1 << 20];
        for _ in 0..40 {
            w.write_all(&chunk).unwrap();
        }
        w.write_all(b"\nb,c\n").unwrap();
    }
    let r = timed(&p).unwrap();
    let Document::Sheet { sheets } = &r.document else { panic!() };
    let cell = &sheets[0].rows[0][1];
    assert!(cell.chars().count() <= limits::MAX_CELL_CHARS + 1);
    assert_eq!(sheets[0].rows[1], vec!["b".to_owned(), "c".to_owned()]);
    fs::remove_file(p).ok();
}

#[test]
fn large_csv_streams_and_stops_at_the_cap() {
    let p = temp("big.csv");
    {
        let mut w = BufWriter::new(File::create(&p).unwrap());
        let line = b"2026-11-01T00:00:00Z,sensor-1,18.0,44,ok\n";
        let block: Vec<u8> = line.iter().copied().cycle().take(line.len() * 25_000).collect();
        // ~250 MB: bigger than the 100 MB limit for whole-file formats.
        for _ in 0..240 {
            w.write_all(&block).unwrap();
        }
    }
    let start = Instant::now();
    let r = open_path(&p).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5), "should stop early, took {:?}", start.elapsed());
    let Document::Sheet { sheets } = &r.document else { panic!() };
    assert!(sheets[0].truncated);
    let cells: usize = sheets[0].rows.iter().map(Vec::len).sum();
    assert!(cells <= limits::MAX_CELLS_PER_SHEET);

    // The deadline is enforced too.
    let e = open_file_with_timeout(File::open(&p).unwrap(), "big.csv", Duration::ZERO).unwrap_err();
    assert_eq!(e.code(), "timeout");
    fs::remove_file(p).ok();
}

#[test]
fn files_over_one_gigabyte_are_refused_without_reading() {
    let p = temp("huge.csv");
    let f = File::create(&p).unwrap();
    f.set_len(limits::MAX_STREAMED_FILE_BYTES + 1).unwrap(); // sparse: no disk used
    drop(f);
    let start = Instant::now();
    assert_eq!(open_file(File::open(&p).unwrap(), "huge.csv").unwrap_err().code(), "too_large");
    assert!(start.elapsed() < Duration::from_secs(1));
    fs::remove_file(p).ok();
}

#[test]
fn deeply_nested_json_and_markdown() {
    let p = temp("deep.json");
    fs::write(&p, "[".repeat(200_000) + &"]".repeat(200_000)).unwrap();
    let r = timed(&p).unwrap();
    assert!(matches!(r.document, Document::Text { .. }), "falls back to raw text");

    let p = temp("deep.md");
    fs::write(&p, "> ".repeat(50_000) + "x\n" + &"- ".repeat(20_000) + "y\n").unwrap();
    assert!(timed(&p).is_ok());
}

#[test]
fn errors_never_carry_document_text() {
    // Every error message is a fixed string.
    for name in ["hostile_zip_bomb.xlsx", "hostile_xxe.docx", "hostile_random.docx", "hostile_deep.docx"] {
        let e = timed(&fixture(name)).unwrap_err();
        let shown = format!("{e} {}", e.user_message());
        assert!(!shown.contains("example.invalid") && !shown.contains("steal"), "{shown}");
    }
}

#[test]
fn slide_with_thousands_of_shapes_is_cut() {
    let r = timed(&fixture("hostile_many_shapes.pptx")).unwrap();
    let Document::Slides { slides, truncated, .. } = &r.document else { panic!() };
    assert!(*truncated);
    assert!(slides[0].shapes.len() <= limits::MAX_SHAPES_PER_SLIDE);
}

#[test]
fn odt_repeat_bomb_is_capped() {
    let r = timed(&fixture("hostile_odt_repeat.odt")).unwrap();
    let Document::Flow { blocks, truncated } = &r.document else { panic!() };
    assert!(*truncated);
    let Some(doc_core::Block::Table { rows, .. }) = blocks.first() else { panic!() };
    assert!(rows.len() <= 2_000 && rows.iter().all(|r| r.len() <= 64));
}

#[test]
fn copy_protected_ebook_is_refused() {
    assert_eq!(err_code("hostile_drm.epub"), "encrypted");
}

#[test]
fn deeply_nested_rtf() {
    assert_eq!(err_code("hostile_deep.rtf"), "corrupt");
}

#[test]
fn rtf_with_huge_binary_length_and_random_bytes() {
    let p = temp("bin.rtf");
    fs::write(&p, b"{\\rtf1 kept\\bin4294967295 \xff\xfe}").unwrap();
    assert!(timed(&p).is_ok());
    let p = temp("noise.rtf");
    let mut noise = b"{\\rtf1 ".to_vec();
    let mut x: u32 = 7;
    for _ in 0..2_000_000 {
        x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        noise.push((x >> 16) as u8);
    }
    fs::write(&p, &noise).unwrap();
    let r = timed(&p);
    assert!(r.is_ok() || r.as_ref().is_err_and(|e| e.code() == "corrupt"), "{:?}", r.err());
}

/// An old-style (OLE) file the container library refuses, holding `name` as a part name.
fn broken_ole(file: &str, name: &str) -> PathBuf {
    let mut bytes = vec![0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    bytes.extend(std::iter::repeat_n(0x5Au8, 3000));
    bytes.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
    bytes.extend(std::iter::repeat_n(0u8, 700));
    let p = temp(file);
    fs::write(&p, bytes).unwrap();
    p
}

#[test]
fn old_word_and_powerpoint_files_say_so_instead_of_damaged() {
    let e = timed(&broken_ole("old.doc", "WordDocument")).unwrap_err();
    assert_eq!(e.code(), "unsupported");
    assert!(e.user_message().contains(".doc"), "{}", e.user_message());
    let e = timed(&broken_ole("old.ppt", "PowerPoint Document")).unwrap_err();
    assert!(e.user_message().contains(".ppt"));
    // A password-protected .docx or .xlsx is stored the same way.
    assert_eq!(timed(&broken_ole("locked.docx", "EncryptedPackage")).unwrap_err().code(), "encrypted");
    // Anything else in that wrapper is still reported as damaged.
    assert_eq!(timed(&broken_ole("junk.xls", "Nothing")).unwrap_err().code(), "corrupt");
}

