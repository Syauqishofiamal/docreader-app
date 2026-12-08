//! Builds a flowing document (headings, paragraphs, lists, tables, pictures)
//! for the readers that produce one, with the shared output limits.

use crate::limits;
use crate::model::{Block, Document, Run, push_run, runs_are_blank};

/// Most rows and columns kept from one table.
pub const MAX_TABLE_ROWS: usize = 2_000;
pub const MAX_TABLE_COLS: usize = 64;

#[derive(Default)]
pub struct Flow {
    pub blocks: Vec<Block>,
    pub truncated: bool,
    kept: usize,
}

impl Flow {
    pub fn new() -> Self {
        Flow::default()
    }

    /// Counts text against the document's text limit; false once it is used up.
    pub fn take_text(&mut self, len: usize) -> bool {
        if self.kept.saturating_add(len) > limits::MAX_FLOW_TEXT_BYTES {
            self.truncated = true;
            return false;
        }
        self.kept += len;
        true
    }

    fn push(&mut self, block: Block) {
        if self.blocks.len() >= limits::MAX_BLOCKS {
            self.truncated = true;
            return;
        }
        self.blocks.push(block);
    }

    pub fn paragraph(&mut self, mut runs: Vec<Run>) {
        if let Some(numbered) = typed_marker(&mut runs) {
            self.list_item(numbered, runs);
        } else if !runs_are_blank(&runs) {
            self.push(Block::Paragraph { runs });
        }
    }

    pub fn heading(&mut self, level: u8, runs: Vec<Run>) {
        if !runs_are_blank(&runs) {
            self.push(Block::Heading { level: level.clamp(1, 6), runs });
        }
    }

    /// Adds a list item, joining the list just before it when it is the same kind.
    pub fn list_item(&mut self, ordered: bool, runs: Vec<Run>) {
        if runs_are_blank(&runs) {
            return;
        }
        if let Some(Block::List { ordered: o, items }) = self.blocks.last_mut()
            && *o == ordered
        {
            items.push(runs);
            return;
        }
        self.push(Block::List { ordered, items: vec![runs] });
    }

    pub fn table(&mut self, rows: Vec<Vec<Vec<Run>>>) {
        let rows: Vec<_> = rows.into_iter().filter(|r| !r.is_empty()).collect();
        if rows.iter().any(|r| r.iter().any(|c| !runs_are_blank(c))) {
            self.push(Block::Table { rows, widths: Vec::new(), cells: Vec::new() });
        }
    }

    pub fn picture(&mut self, media: String, alt: Option<String>, width: Option<f32>, height: Option<f32>) {
        let size = |v: Option<f32>| v.filter(|v| v.is_finite() && *v > 0.5 && *v < 20_000.0);
        self.push(Block::Picture { media, alt, width: size(width), height: size(height) });
    }

    pub fn into_document(self) -> Document {
        Document::Flow { blocks: self.blocks, truncated: self.truncated }
    }
}

/// A table being read: rows of cells of runs.
#[derive(Default)]
pub struct TableBuild {
    pub rows: Vec<Vec<Vec<Run>>>,
    pub row: Vec<Vec<Run>>,
    pub cell: Vec<Run>,
    pub truncated: bool,
}

impl TableBuild {
    /// Adds a paragraph's runs to the open cell, on a new line.
    pub fn add_to_cell(&mut self, runs: Vec<Run>) {
        if runs_are_blank(&runs) {
            return;
        }
        if !self.cell.is_empty() {
            push_run(&mut self.cell, "\n", false, false);
        }
        self.cell.extend(runs);
    }

    /// Ends the open cell; `repeat` copies of it (OpenDocument repeats cells).
    pub fn end_cell(&mut self, repeat: usize) {
        let cell = std::mem::take(&mut self.cell);
        let room = MAX_TABLE_COLS.saturating_sub(self.row.len());
        let n = repeat.max(1);
        // Repeated empty cells are only padding; losing them loses nothing.
        if n > room && !runs_are_blank(&cell) {
            self.truncated = true;
        }
        for _ in 0..n.min(room) {
            self.row.push(cell.clone());
        }
    }

    pub fn end_row(&mut self) {
        let row = std::mem::take(&mut self.row);
        // Trailing empty cells (spreadsheet-style padding) are dropped.
        let keep = row.iter().rposition(|c| !runs_are_blank(c)).map_or(0, |i| i + 1);
        let row: Vec<_> = row.into_iter().take(keep).collect();
        if self.rows.len() >= MAX_TABLE_ROWS {
            self.truncated = true;
            return;
        }
        self.rows.push(row);
    }

    /// A table inside a table cell becomes text in that cell.
    pub fn flatten_into(self, outer: &mut TableBuild) {
        for row in self.rows {
            for cell in row {
                if !outer.cell.is_empty() {
                    push_run(&mut outer.cell, " ", false, false);
                }
                outer.cell.extend(cell);
            }
        }
    }
}

/// Bullets people (and some converters) type instead of using a real list.
const TYPED_BULLETS: [char; 15] = ['•', '◦', '▪', '▫', '‣', '⁃', '–', '-', '·', '*', '●', '○', '■', '□', '➢'];

/// A paragraph that starts with a typed list marker and a tab ("•\tMilk",
/// "1.\tStep", "\t2\tStep"), as written by converters that don't make real
/// lists: gives Some(numbered) and takes the marker off. Needs the tab, so
/// ordinary sentences ("- he said", "1. Introduction") are left alone.
pub fn typed_marker(runs: &mut Vec<Run>) -> Option<bool> {
    let first = runs.first_mut()?;
    let body = first.text.trim_start_matches([' ', '\t']);
    let lead = first.text.len() - body.len();
    let (marker, _) = body.split_once('\t')?;
    let count = marker.chars().count();
    let numbered = if count == 1 && marker.chars().all(|c| TYPED_BULLETS.contains(&c)) {
        false
    } else {
        let m = marker.trim_end_matches(['.', ')']);
        let digits = !m.is_empty() && m.len() <= 4 && m.chars().all(|c| c.is_ascii_digit());
        let letters = m.len() < marker.len() && (1..=3).contains(&m.len()) && m.chars().all(|c| c.is_ascii_alphabetic());
        if !(digits || letters) {
            return None;
        }
        true
    };
    let rest = first.text.get(lead + marker.len() + 1..)?.to_owned();
    first.text = rest;
    runs.retain(|r| !r.text.is_empty());
    (!runs_are_blank(runs)).then_some(numbered)
}

/// Points from a length such as "6.5in", "16.51cm", "120mm", "300pt" or "400px".
pub fn points(length: &str) -> Option<f32> {
    let s = length.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(s.len());
    let (value, unit) = s.split_at(split);
    let v: f32 = value.trim().parse().ok().filter(|v: &f32| v.is_finite())?;
    let pt = match unit.trim() {
        "in" => v * 72.0,
        "cm" => v * 72.0 / 2.54,
        "mm" => v * 72.0 / 25.4,
        "pt" => v,
        "pc" => v * 12.0,
        "px" | "" => v * 0.75,
        _ => return None,
    };
    (pt > 0.0).then_some(pt)
}

/// Collapses runs of whitespace the way HTML does, given whether the text
/// before ended in a space.
pub fn collapse_space(text: &str, after_space: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = after_space;
    for c in text.chars() {
        if c.is_ascii_whitespace() {
            if !space {
                out.push(' ');
                space = true;
            }
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

/// Trims the leading space of the first run and the trailing space of the last.
pub fn trim_runs(mut runs: Vec<Run>) -> Vec<Run> {
    if let Some(first) = runs.first_mut() {
        first.text = first.text.trim_start_matches(' ').to_owned();
    }
    if let Some(last) = runs.last_mut() {
        last.text = last.text.trim_end_matches(' ').to_owned();
    }
    runs.retain(|r| !r.text.is_empty());
    runs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths_in_points() {
        assert_eq!(points("1in"), Some(72.0));
        assert_eq!(points("2.54cm").map(|v| v.round()), Some(72.0));
        assert_eq!(points("100px"), Some(75.0));
        assert_eq!(points("120"), Some(90.0));
        assert_eq!(points("50%"), None);
        assert_eq!(points("-3in"), None);
        assert_eq!(points("in"), None);
    }

    #[test]
    fn typed_list_markers() {
        let r = |t: &str| {
            let mut runs = vec![Run { text: t.into(), ..Run::default() }];
            let n = typed_marker(&mut runs);
            (n, runs.first().map(|r| r.text.clone()).unwrap_or_default())
        };
        assert_eq!(r("•\tMilk"), (Some(false), "Milk".into()));
        assert_eq!(r("\t•\tMilk"), (Some(false), "Milk".into()));
        assert_eq!(r("\t2\tStep"), (Some(true), "Step".into()));
        assert_eq!(r("b)\tStep"), (Some(true), "Step".into()));
        assert_eq!(r("1. Introduction"), (None, "1. Introduction".into()));
        assert_eq!(r("Note\tthis"), (None, "Note\tthis".into()));
        assert_eq!(r("2026\tbudget"), (Some(true), "budget".into()));
        assert_eq!(r("12345\tbig"), (None, "12345\tbig".into()));
    }

    #[test]
    fn whitespace_collapses() {
        assert_eq!(collapse_space("  a \n\t b ", false), " a b ");
        assert_eq!(collapse_space("  a", true), "a");
    }

    #[test]
    fn tables_drop_padding_and_cap_columns() {
        let mut t = TableBuild::default();
        t.cell.push(Run { text: "x".into(), ..Run::default() });
        t.end_cell(1);
        t.end_cell(5000);
        t.end_row();
        assert_eq!(t.rows.len(), 1);
        assert_eq!(t.rows.first().map(Vec::len), Some(1));
        assert!(!t.truncated, "empty padding is not lost content");
        t.cell.push(Run { text: "y".into(), ..Run::default() });
        t.end_cell(5000);
        assert!(t.truncated);
    }
}
