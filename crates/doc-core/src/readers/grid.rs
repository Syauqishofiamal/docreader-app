//! Builds the display grid for one sheet with bounded memory, and formats
//! cell values as text.

use crate::limits;
use crate::model::{Sheet, clip};

/// Collects (row, col, text) cells as they stream in, then lays them out.
/// At most `MAX_CELLS_PER_SHEET` filled cells are kept and at most
/// `MAX_GRID_SLOTS` slots (filled + padding) are built.
pub struct GridBuilder {
    cells: Vec<(u32, u32, String)>,
    truncated: bool,
}

impl GridBuilder {
    pub fn new() -> Self {
        GridBuilder { cells: Vec::new(), truncated: false }
    }

    /// Returns false once the sheet is full, so the caller can stop reading.
    pub fn push(&mut self, row: u32, col: u32, text: String) -> bool {
        if text.is_empty() {
            return true;
        }
        if self.cells.len() >= limits::MAX_CELLS_PER_SHEET {
            self.truncated = true;
            return false;
        }
        self.cells.push((row, col, clip(&text, limits::MAX_CELL_CHARS)));
        true
    }

    pub fn finish(mut self, name: String, hidden: bool) -> Sheet {
        let mut truncated = self.truncated;
        self.cells.sort_by_key(|&(r, c, _)| (r, c));
        let min_row = self.cells.iter().map(|c| c.0).min().unwrap_or(0);
        let min_col = self.cells.iter().map(|c| c.1).min().unwrap_or(0);

        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut slots: usize = 0;
        for (r, c, text) in self.cells {
            let ri = (r - min_row) as usize;
            let ci = (c - min_col) as usize;
            // Empty rows in between cost one slot each.
            let new_rows = (ri + 1).saturating_sub(rows.len());
            let row_len_now = rows.get(ri).map_or(0, Vec::len);
            let pad = (ci + 1).saturating_sub(row_len_now);
            if slots.saturating_add(new_rows).saturating_add(pad) > limits::MAX_GRID_SLOTS {
                truncated = true;
                break;
            }
            slots += new_rows + pad;
            if new_rows > 0 {
                rows.resize_with(ri + 1, Vec::new);
            }
            if let Some(row) = rows.get_mut(ri) {
                if row.len() <= ci {
                    row.resize(ci + 1, String::new());
                }
                if let Some(slot) = row.get_mut(ci) {
                    *slot = text;
                }
            }
        }
        Sheet { name: clip(&name, limits::MAX_NAME_CHARS), rows, truncated, hidden }
    }
}

/// Formats a number the way a spreadsheet shows it by default:
/// 15 significant digits, no trailing ".0".
pub fn fmt_number(f: f64) -> String {
    if !f.is_finite() {
        return String::from("#NUM!");
    }
    if f.fract() == 0.0 && f.abs() < 1e15 {
        return format!("{}", f as i64);
    }
    let rounded: f64 = format!("{f:.14e}").parse().unwrap_or(f);
    format!("{rounded}")
}

/// Turns spreadsheet date parts into ISO-like text.
pub fn fmt_datetime(parts: (u16, u8, u8, u8, u8, u8, u16), is_duration: bool, serial: f64) -> String {
    let (y, mo, d, h, mi, s, _ms) = parts;
    if is_duration {
        let total = (serial * 86_400.0).round() as i64;
        return format!("{}:{:02}:{:02}", total / 3600, (total / 60) % 60, total % 60);
    }
    if serial < 1.0 {
        return format!("{h:02}:{mi:02}:{s:02}");
    }
    if h == 0 && mi == 0 && s == 0 {
        return format!("{y:04}-{mo:02}-{d:02}");
    }
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_like_a_spreadsheet() {
        assert_eq!(fmt_number(42.0), "42");
        assert_eq!(fmt_number(0.1 + 0.2), "0.3");
        assert_eq!(fmt_number(-1.5), "-1.5");
    }

    #[test]
    fn grid_pads_sparse_cells_within_budget() {
        let mut g = GridBuilder::new();
        g.push(0, 0, "a".into());
        g.push(2, 3, "b".into());
        let s = g.finish("S".into(), false);
        assert_eq!(s.rows.len(), 3);
        assert_eq!(s.rows.get(2).map(Vec::len), Some(4));
        assert!(!s.truncated);
    }

    #[test]
    fn far_apart_cells_are_truncated_not_allocated() {
        let mut g = GridBuilder::new();
        // Alternating between column 0 and column 16,000 forces wide padding.
        for r in 0..200u32 {
            g.push(r * 5000, (r % 2) * 16_000, "x".into());
        }
        let s = g.finish("S".into(), false);
        assert!(s.truncated);
        let slots: usize = s.rows.len() + s.rows.iter().map(Vec::len).sum::<usize>();
        assert!(slots <= limits::MAX_GRID_SLOTS + 16_001);
    }
}
