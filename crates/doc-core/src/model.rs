//! What doc-core returns to the frontend, serialized as JSON.
//! The frontend renders it with createElement + textContent only.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct OpenResult {
    pub name: String,
    pub size: u64,
    /// Detected format, e.g. "xlsx".
    pub format: &'static str,
    pub format_label: &'static str,
    pub extension_mismatch: Option<ExtensionMismatch>,
    pub document: Document,
    pub info: Option<DocInfo>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ExtensionMismatch {
    pub claimed: String,
    pub actual: &'static str,
    pub actual_label: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Document {
    Sheet { sheets: Vec<Sheet> },
    Flow { blocks: Vec<Block>, truncated: bool },
    /// Pages are rendered and counted by the PDF viewer in the UI.
    Pages { page_count: Option<u32> },
    Text { content: String, kind_of_text: &'static str, truncated: bool },
    /// A picture: the WebView decodes it. Size is as displayed (after EXIF rotation).
    Image { width: u32, height: u32 },
    /// A presentation: slide size in EMU (914,400 per inch) and each slide's shapes.
    Slides { width: u32, height: u32, slides: Vec<Slide>, truncated: bool },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Slide {
    /// 1-based, as PowerPoint numbers them.
    pub number: u32,
    pub hidden: bool,
    /// "#rrggbb": the slide's own, its layout's or its master's background.
    pub background: String,
    /// A picture filling the background, by its name inside the zip.
    pub background_media: Option<String>,
    /// "#rrggbb" for text that sets no colour of its own (the theme's text colour).
    pub text_color: String,
    /// Shapes in drawing order: the master's and layout's own shapes (logos,
    /// bands) first, then the slide's.
    pub shapes: Vec<Shape>,
}

/// A shape on a slide. Position and size are fractions of the slide (0..1).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shape {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Clockwise, in degrees.
    pub rotation: f32,
    /// "#rrggbb" fill and outline, when the shape has them.
    pub fill: Option<String>,
    pub line: Option<String>,
    /// Outline width in points.
    pub line_width: f32,
    /// rect, ellipse or round (rounded rectangle).
    pub geometry: &'static str,
    #[serde(flatten)]
    pub content: ShapeContent,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ShapeContent {
    /// Text. `title` for title placeholders; `anchor` is t, ctr or b.
    Text { paragraphs: Vec<SlidePara>, title: bool, anchor: &'static str },
    /// A picture stored in the file, by its name inside the zip ("ppt/media/image1.png").
    /// `crop` is the part cut off each side (left, top, right, bottom) as fractions.
    Picture { media: String, alt: Option<String>, crop: Option<[f32; 4]> },
    Table { rows: Vec<Vec<String>> },
    /// Something shown only as a labelled box (a chart or diagram).
    Placeholder { label: &'static str },
    /// A filled or outlined shape with no text (a band, a box, a circle).
    Decoration,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SlidePara {
    pub runs: Vec<SlideRun>,
    pub level: u8,
    pub bullet: bool,
    /// A numbered bullet (1., 2., 3.); the viewer counts them.
    pub numbered: bool,
    /// l, ctr, r or just.
    pub align: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SlideRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    /// Points.
    pub size: f32,
    /// "#rrggbb", when the run, its shape or its text style sets a colour;
    /// otherwise the slide's `text_color`.
    pub color: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub truncated: bool,
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Block {
    Heading { level: u8, runs: Vec<Run> },
    Paragraph { runs: Vec<Run> },
    List { ordered: bool, items: Vec<Vec<Run>> },
    Table {
        rows: Vec<Vec<Vec<Run>>>,
        /// Word only: the file's column widths, as fractions of the table's width.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        widths: Vec<f32>,
        /// Word only: each cell's merging, alignment and shading, in the same
        /// order as `rows`. Cells hidden under a merged cell are not in `rows`.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        cells: Vec<Vec<CellLayout>>,
    },
    /// A picture stored in the file, by its name inside the zip
    /// ("word/media/image1.png"), with its size in points when the file says.
    Picture { media: String, alt: Option<String>, width: Option<f32>, height: Option<f32> },
}

/// How a Word table cell is laid out.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CellLayout {
    pub colspan: u16,
    pub rowspan: u16,
    /// "", "center" or "right".
    pub align: &'static str,
    /// "", "center" or "bottom".
    pub valign: &'static str,
    /// "#rrggbb" shading.
    pub fill: Option<String>,
}

impl Default for CellLayout {
    fn default() -> Self {
        CellLayout { colspan: 1, rowspan: 1, align: "", valign: "", fill: None }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct DocInfo {
    pub title: Option<String>,
    pub author: Option<String>,
    pub last_modified_by: Option<String>,
    pub created: Option<String>,
    pub modified: Option<String>,
    pub application: Option<String>,
    pub hidden_sheets: Vec<String>,
    pub comments: Vec<Comment>,
    pub tracked_changes: Option<TrackedChanges>,
    /// Photos: the camera, when it was taken, and where (from EXIF).
    pub camera: Option<String>,
    pub taken: Option<String>,
    pub location: Option<Location>,
    /// Presentations: speaker notes and slides hidden from the show.
    pub speaker_notes: Vec<SpeakerNote>,
    pub hidden_slides: Vec<u32>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SpeakerNote {
    pub slide: u32,
    pub text: String,
}

/// Where a photo was taken, in decimal degrees.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Location {
    pub latitude: f64,
    pub longitude: f64,
}

impl DocInfo {
    pub fn is_empty(&self) -> bool {
        *self == DocInfo::default()
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Comment {
    pub author: String,
    #[serde(rename = "where")]
    pub location: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct TrackedChanges {
    pub insertions: usize,
    pub deletions: usize,
    pub items: Vec<TrackedChange>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct TrackedChange {
    /// "ins" or "del"
    pub kind: &'static str,
    pub author: String,
    pub text: String,
}

/// Appends text to a run list, merging with the last run when the style matches.
pub(crate) fn push_run(runs: &mut Vec<Run>, text: &str, bold: bool, italic: bool) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = runs.last_mut()
        && last.bold == bold
        && last.italic == italic
    {
        last.text.push_str(text);
        return;
    }
    runs.push(Run { text: text.to_owned(), bold, italic });
}

pub(crate) fn runs_are_blank(runs: &[Run]) -> bool {
    runs.iter().all(|r| r.text.trim().is_empty())
}

/// Cuts a string to at most `max` characters, on a char boundary.
pub(crate) fn clip(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((i, _)) => {
            let mut out = s.get(..i).unwrap_or_default().to_owned();
            out.push('…');
            out
        }
        None => s.to_owned(),
    }
}
