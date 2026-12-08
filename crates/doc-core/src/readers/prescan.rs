//! Size checks that run before the spreadsheet library on formats where the
//! library allocates a full rows x columns grid up front (xls and ods).
//! A hostile file with two far-apart cells would otherwise make it try to
//! allocate billions of cells, which aborts the app.

use std::io::{BufReader, Read, Seek};

use zip::ZipArchive;

use crate::budget::{Budget, Ticker};
use crate::error::{DocError, Result};
use crate::limits;
use crate::xml::{Ev, XmlReader, attr};
use crate::zipguard::map_zip_err;

#[derive(Default)]
struct Bounds {
    min_r: u32,
    max_r: u32,
    min_c: u32,
    max_c: u32,
    any: bool,
}

impl Bounds {
    fn add(&mut self, r: u32, c: u32) {
        if !self.any {
            *self = Bounds { min_r: r, max_r: r, min_c: c, max_c: c, any: true };
            return;
        }
        self.min_r = self.min_r.min(r);
        self.max_r = self.max_r.max(r);
        self.min_c = self.min_c.min(c);
        self.max_c = self.max_c.max(c);
    }

    fn dense_cells(&self) -> u64 {
        if !self.any {
            return 0;
        }
        u64::from(self.max_r - self.min_r + 1).saturating_mul(u64::from(self.max_c - self.min_c + 1))
    }
}

fn u16_at(d: &[u8], i: usize) -> Option<u32> {
    let b = d.get(i..i + 2)?;
    Some(u32::from(u16::from_le_bytes([*b.first()?, *b.get(1)?])))
}

/// Walks the BIFF records of an .xls workbook stream and checks every
/// sheet's grid size. Also detects password protection.
pub fn check_xls<R: Read + Seek>(reader: R, budget: &Budget) -> Result<()> {
    let mut cfb = cfb::CompoundFile::open(reader).map_err(|_| DocError::Corrupt("xls container"))?;
    if cfb.exists("/EncryptedPackage") {
        return Err(DocError::Encrypted);
    }
    let name = if cfb.exists("/Workbook") {
        "/Workbook"
    } else if cfb.exists("/Book") {
        "/Book"
    } else if cfb.exists("/WordDocument") {
        return Err(DocError::OldOffice("doc"));
    } else if cfb.exists("/PowerPoint Document") {
        return Err(DocError::OldOffice("ppt"));
    } else {
        return Err(DocError::Unsupported("ole file"));
    };
    let stream = cfb.open_stream(name).map_err(|_| DocError::Corrupt("xls stream"))?;
    let mut s = BufReader::new(stream);
    let mut ticker = Ticker::new(budget, 8192);
    let mut bounds = Bounds::default();
    let mut header = [0u8; 4];
    let mut data = vec![0u8; 8224];
    loop {
        ticker.tick()?;
        match s.read_exact(&mut header) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(_) => return Err(DocError::Corrupt("xls record")),
        }
        let typ = u16::from_le_bytes([header[0], header[1]]);
        let len = usize::from(u16::from_le_bytes([header[2], header[3]]));
        let body = data.get_mut(..len).ok_or(DocError::Corrupt("xls record length"))?;
        if s.read_exact(body).is_err() {
            break; // truncated stream: let the library report it
        }
        let d: &[u8] = body;
        match typ {
            0x002F => return Err(DocError::Encrypted), // FILEPASS
            0x0809 => {
                // BOF: a new substream (sheet) starts
                if bounds.dense_cells() > limits::MAX_DENSE_CELLS {
                    return Err(DocError::TooLarge("sheet grid"));
                }
                bounds = Bounds::default();
            }
            // NUMBER, LABEL, BOOLERR, LABELSST, RK, FORMULA, BLANK, RSTRING
            0x0203 | 0x0204 | 0x0205 | 0x00FD | 0x027E | 0x0006 | 0x0201 | 0x00D6 => {
                if let (Some(r), Some(c)) = (u16_at(d, 0), u16_at(d, 2)) {
                    bounds.add(r, c);
                }
            }
            // MULRK, MULBLANK: row, first col, ..., last col
            0x00BD | 0x00BE => {
                if let (Some(r), Some(c1), Some(c2)) = (u16_at(d, 0), u16_at(d, 2), u16_at(d, len.saturating_sub(2))) {
                    bounds.add(r, c1);
                    bounds.add(r, c2);
                }
            }
            _ => {}
        }
        if bounds.dense_cells() > limits::MAX_DENSE_CELLS {
            return Err(DocError::TooLarge("sheet grid"));
        }
    }
    Ok(())
}

/// Scans content.xml of an .ods file, expanding repeat counts the way the
/// library will, and checks both the final grid and the per-row buffers.
pub fn check_ods<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<()> {
    let entry = zip.by_name("content.xml").map_err(map_zip_err)?;
    let mut r = XmlReader::new(BufReader::new(entry), budget);

    let parse_rep = |attrs: &[(String, String)], key: &str| -> u64 {
        attr(attrs, key).and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(1).max(1)
    };

    // Per table
    let mut row_idx: u64 = 0;
    let mut first_row: Option<u64> = None;
    let mut last_row_end: u64 = 0;
    let mut width: u64 = 0;
    let mut materialized: u64 = 0;
    // Per row
    let mut row_rep: u64 = 1;
    let mut col: u64 = 0;
    let mut row_last_filled: u64 = 0;
    // Per cell
    let mut cell_rep: u64 = 1;
    let mut cell_filled = false;
    let mut in_cell = false;

    loop {
        match r.next()? {
            Ev::Start { name, attrs } | Ev::Empty { name, attrs } if name == "table" && attrs.iter().any(|(k, _)| k == "name") => {
                let dense = last_row_end.saturating_sub(first_row.unwrap_or(0)).saturating_mul(width);
                if dense > limits::MAX_DENSE_CELLS {
                    return Err(DocError::TooLarge("sheet grid"));
                }
                row_idx = 0;
                first_row = None;
                last_row_end = 0;
                width = 0;
                materialized = 0;
            }
            Ev::Start { name, attrs } if name == "table-row" => {
                row_rep = parse_rep(&attrs, "number-rows-repeated");
                col = 0;
                row_last_filled = 0;
            }
            Ev::Empty { name, attrs } if name == "table-row" => {
                row_idx = row_idx.saturating_add(parse_rep(&attrs, "number-rows-repeated"));
            }
            Ev::Start { name, attrs } if name == "table-cell" || name == "covered-table-cell" => {
                cell_rep = parse_rep(&attrs, "number-columns-repeated");
                cell_filled = attr(&attrs, "value-type").is_some() || attr(&attrs, "formula").is_some();
                in_cell = true;
            }
            Ev::Empty { name, attrs } if name == "table-cell" || name == "covered-table-cell" => {
                let rep = parse_rep(&attrs, "number-columns-repeated");
                let filled = attr(&attrs, "value-type").is_some() || attr(&attrs, "formula").is_some();
                if filled {
                    row_last_filled = col.saturating_add(rep);
                }
                col = col.saturating_add(rep);
            }
            Ev::Text(t) if in_cell && !t.trim().is_empty() => cell_filled = true,
            Ev::End { name } if name == "table-cell" || name == "covered-table-cell" => {
                if cell_filled {
                    row_last_filled = col.saturating_add(cell_rep);
                }
                col = col.saturating_add(cell_rep);
                in_cell = false;
            }
            Ev::End { name } if name == "table-row" => {
                let filled_cols = row_last_filled.min(16_384);
                if filled_cols > 0 {
                    first_row.get_or_insert(row_idx);
                    last_row_end = row_idx.saturating_add(row_rep);
                    width = width.max(filled_cols);
                    materialized = materialized.saturating_add(filled_cols);
                }
                row_idx = row_idx.saturating_add(row_rep);
                let dense = last_row_end.saturating_sub(first_row.unwrap_or(0)).saturating_mul(width);
                if dense > limits::MAX_DENSE_CELLS || materialized > limits::MAX_DENSE_CELLS {
                    return Err(DocError::TooLarge("sheet grid"));
                }
            }
            Ev::Eof => break,
            _ => {}
        }
    }
    let dense = last_row_end.saturating_sub(first_row.unwrap_or(0)).saturating_mul(width);
    if dense > limits::MAX_DENSE_CELLS {
        return Err(DocError::TooLarge("sheet grid"));
    }
    Ok(())
}

/// xlsb: the library allocates each record's claimed length before reading
/// it. Reject any record that claims more bytes than its part really has.
/// For an old-style (OLE) file the container library refuses: tells a
/// password-protected Office file or an old Word or PowerPoint file by the
/// part names stored in it, so the message is right. Only reads names; never
/// parses the file.
pub fn ole_by_names<R: Read>(reader: R, budget: &Budget) -> Result<Option<DocError>> {
    let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
    let wanted = [
        (utf16("EncryptedPackage"), DocError::Encrypted),
        (utf16("WordDocument"), DocError::OldOffice("doc")),
        (utf16("PowerPoint Document"), DocError::OldOffice("ppt")),
    ];
    let keep = wanted.iter().map(|(n, _)| n.len()).max().unwrap_or(0);
    let mut found = [false; 3];
    let mut window: Vec<u8> = Vec::with_capacity(256 * 1024 + keep);
    let mut buf = vec![0u8; 256 * 1024];
    let mut reader = reader.take(limits::MAX_FILE_BYTES);
    loop {
        budget.check()?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        window.extend_from_slice(buf.get(..n).unwrap_or_default());
        for (i, (name, _)) in wanted.iter().enumerate() {
            if window.windows(name.len()).any(|w| w == name.as_slice())
                && let Some(f) = found.get_mut(i)
            {
                *f = true;
            }
        }
        // Keep the tail, so a name split between two reads is still found.
        let cut = window.len().saturating_sub(keep);
        window.drain(..cut);
    }
    Ok(wanted.into_iter().zip(found).find(|(_, f)| *f).map(|((_, e), _)| e))
}

pub fn check_xlsb<R: Read + Seek>(zip: &mut ZipArchive<R>, budget: &Budget) -> Result<()> {
    let names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok())
        .filter(|n| n.ends_with(".bin") && !n.ends_with("vbaProject.bin"))
        .map(|n| n.into_owned())
        .collect();
    for name in names {
        let entry = zip.by_name(&name).map_err(map_zip_err)?;
        let size = entry.size();
        let mut r = BufReader::new(entry);
        let mut ticker = Ticker::new(budget, 8192);
        let mut pos: u64 = 0;
        let mut byte = [0u8; 1];
        let mut next = |r: &mut BufReader<_>, pos: &mut u64| -> Result<Option<u8>> {
            match r.read(&mut byte) {
                Ok(0) => Ok(None),
                Ok(_) => {
                    *pos += 1;
                    Ok(Some(byte[0]))
                }
                Err(_) => Err(DocError::Corrupt("xlsb part")),
            }
        };
        loop {
            ticker.tick()?;
            // record type: 1-2 bytes
            let Some(b) = next(&mut r, &mut pos)? else { break };
            if b & 0x80 != 0 && next(&mut r, &mut pos)?.is_none() {
                return Err(DocError::Corrupt("xlsb record"));
            }
            // record length: 1-4 bytes, 7 bits each
            let mut len: u64 = 0;
            for i in 0..4 {
                let Some(b) = next(&mut r, &mut pos)? else { return Err(DocError::Corrupt("xlsb record")) };
                len |= u64::from(b & 0x7F) << (7 * i);
                if b & 0x80 == 0 {
                    break;
                }
            }
            if len > size.saturating_sub(pos) {
                return Err(DocError::Corrupt("xlsb record length"));
            }
            std::io::copy(&mut r.by_ref().take(len), &mut std::io::sink()).map_err(|_| DocError::Corrupt("xlsb part"))?;
            pos += len;
        }
    }
    Ok(())
}
