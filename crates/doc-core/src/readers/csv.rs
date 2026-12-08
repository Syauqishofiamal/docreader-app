//! CSV / TSV as a stream: fixed buffers, each cell capped, and reading stops
//! at the display cap. A 1 GB file costs about the same as a 1 MB one.

use std::io::Read;

use csv_core::{ReadFieldResult, ReaderBuilder};

use crate::budget::{Budget, Ticker};
use crate::error::Result;
use crate::limits;
use crate::model::{Document, Sheet};
use crate::readers::grid::GridBuilder;

/// Bytes kept per cell before it is cut (UTF-8 can use 4 bytes per char).
const MAX_CELL_BYTES: usize = limits::MAX_CELL_CHARS * 4;

pub fn read<R: Read>(mut input: R, delimiter: u8, name: &str, budget: &Budget) -> Result<Document> {
    let mut parser = ReaderBuilder::new().delimiter(delimiter).build();
    let mut grid = GridBuilder::new();
    let mut ticker = Ticker::new(budget, 256);

    let mut inbuf = vec![0u8; 64 * 1024];
    let (mut start, mut end) = (0usize, 0usize);
    let mut eof = false;
    let mut out = [0u8; 8 * 1024];
    let mut field: Vec<u8> = Vec::new();
    let (mut row, mut col): (u32, u32) = (0, 0);
    let mut first_field = true;

    loop {
        if start >= end && !eof {
            ticker.tick()?;
            let n = input.read(&mut inbuf)?;
            start = 0;
            end = n;
            eof = n == 0;
        }
        let chunk = inbuf.get(start..end).unwrap_or_default();
        let (res, nin, nout) = parser.read_field(chunk, &mut out);
        start += nin;
        if field.len() < MAX_CELL_BYTES {
            let room = MAX_CELL_BYTES - field.len();
            field.extend_from_slice(out.get(..nout.min(room)).unwrap_or_default());
        }
        match res {
            ReadFieldResult::InputEmpty | ReadFieldResult::OutputFull => continue,
            ReadFieldResult::Field { record_end } => {
                let bytes = if first_field { field.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&field) } else { &field };
                first_field = false;
                let text = String::from_utf8_lossy(bytes).into_owned();
                field.clear();
                if !grid.push(row, col, text) {
                    break;
                }
                if record_end {
                    row = row.saturating_add(1);
                    col = 0;
                } else {
                    col = col.saturating_add(1);
                }
            }
            ReadFieldResult::End => break,
        }
    }
    let sheet: Sheet = grid.finish(name.to_owned(), false);
    Ok(Document::Sheet { sheets: vec![sheet] })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::indexing_slicing)]
    use super::*;
    use std::time::Duration;

    fn rows(input: &str, delim: u8) -> Vec<Vec<String>> {
        let b = Budget::new(Duration::from_secs(5));
        match read(input.as_bytes(), delim, "t", &b).unwrap() {
            Document::Sheet { mut sheets } => sheets.remove(0).rows,
            _ => unreachable!(),
        }
    }

    #[test]
    fn parses_quotes_and_bom() {
        let r = rows("\u{feff}a,\"b,c\",\"d \"\"q\"\"\"\nx,,z\n", b',');
        assert_eq!(r[0], vec!["a", "b,c", "d \"q\""]);
        assert_eq!(r[1], vec!["x", "", "z"]);
    }

    #[test]
    fn tabs() {
        assert_eq!(rows("a\tb\n", b'\t')[0], vec!["a", "b"]);
    }
}
