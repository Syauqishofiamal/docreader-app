//! Every safety limit in one place. Each file is untrusted input, so each
//! limit bounds memory, CPU time or output size for a hostile file.

use std::time::Duration;

const MB: u64 = 1024 * 1024;

/// CSV, TSV and plain text are read as a stream and stop at the display caps,
/// so they may be large.
pub const MAX_STREAMED_FILE_BYTES: u64 = 1024 * MB;
/// Formats that are loaded whole (xlsx, docx, xls, ...).
pub const MAX_FILE_BYTES: u64 = 100 * MB;
/// The PDF engine needs the whole file in memory.
pub const MAX_PDF_BYTES: u64 = 200 * MB;
/// Pictures are decoded by the WebView, which needs the whole file.
pub const MAX_IMAGE_BYTES: u64 = 50 * MB;
/// Decoded picture size (width x height). A small file can claim a huge
/// picture; this refuses it before anything decodes it. 120 MP still fits
/// the 108 MP photos some phones take.
pub const MAX_IMAGE_PIXELS: u64 = 120_000_000;
pub const MAX_IMAGE_SIDE: u32 = 30_000;
/// Slides read from a presentation, and shapes per slide.
pub const MAX_SLIDES: usize = 1_000;
pub const MAX_SHAPES_PER_SLIDE: usize = 500;
/// One slide, layout, master or notes XML part.
pub const MAX_SLIDE_XML_BYTES: u64 = 20 * MB;
/// One chapter, content or style part of an e-book or OpenDocument file.
pub const MAX_PART_XML_BYTES: u64 = 32 * MB;
/// Chapters read from an e-book.
pub const MAX_CHAPTERS: usize = 3_000;
/// Groups nested inside each other in a Rich Text file.
pub const MAX_RTF_DEPTH: usize = 256;
/// Entries read from one EXIF directory.
pub const MAX_EXIF_ENTRIES: usize = 512;

/// Zip-based formats (zip bomb defence).
pub const MAX_ZIP_ENTRIES: usize = 10_000;
pub const MAX_ZIP_UNCOMPRESSED_BYTES: u64 = 300 * MB;
pub const MAX_ZIP_RATIO: u64 = 100;

/// Cells shown per sheet; past this `truncated = true`.
pub const MAX_CELLS_PER_SHEET: usize = 200_000;
/// Grid slots (filled + empty padding) built per sheet for display.
pub const MAX_GRID_SLOTS: usize = 1_000_000;
/// Grid size the spreadsheet library may allocate for xls / ods, checked by a
/// pre-scan before the library runs (it allocates rows x columns up front).
pub const MAX_DENSE_CELLS: u64 = 2_000_000;
pub const MAX_SHEETS: usize = 1_000;
/// Excel's own limit for text in one cell.
pub const MAX_CELL_CHARS: usize = 32_767;

/// Plain text shown.
pub const MAX_TEXT_SHOWN_BYTES: u64 = 5 * MB;
/// Text kept from a Word document or Markdown file.
pub const MAX_FLOW_TEXT_BYTES: usize = 20 * 1024 * 1024;
pub const MAX_BLOCKS: usize = 200_000;
pub const MAX_XML_DEPTH: usize = 256;

/// Properties, comments and tracked changes shown in "About this file".
pub const MAX_INFO_ITEMS: usize = 500;
pub const MAX_INFO_CHARS: usize = 2_000;
pub const MAX_NAME_CHARS: usize = 255;

/// Bytes read to detect the format.
pub const SNIFF_BYTES: usize = 64 * 1024;

pub const PARSE_TIMEOUT: Duration = Duration::from_secs(20);
