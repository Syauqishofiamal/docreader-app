//! Spreadsheets through calamine. VBA macros are never read or run.

use std::io::{BufReader, Read, Seek};

use calamine::{Data, DataRef, Ods, Reader, SheetType, SheetVisible, Xls, Xlsb, Xlsx, open_workbook_from_rs};

use crate::budget::{Budget, Ticker};
use crate::error::{DocError, Result};
use crate::limits;
use crate::model::{Document, Sheet};
use crate::readers::grid::{GridBuilder, fmt_datetime, fmt_number};

pub struct SheetOutput {
    pub document: Document,
    pub hidden_sheets: Vec<String>,
}

fn data_ref_text(v: &DataRef<'_>) -> String {
    match v {
        DataRef::Int(i) => i.to_string(),
        DataRef::Float(f) => fmt_number(*f),
        DataRef::String(s) => s.clone(),
        DataRef::SharedString(s) => (*s).to_owned(),
        DataRef::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        DataRef::DateTime(d) => fmt_datetime(d.to_ymd_hms_milli(), d.is_duration(), d.as_f64()),
        DataRef::DateTimeIso(s) | DataRef::DurationIso(s) => s.clone(),
        DataRef::Error(e) => e.to_string(),
        DataRef::Empty => String::new(),
    }
}

fn data_text(v: &Data) -> String {
    match v {
        Data::Int(i) => i.to_string(),
        Data::Float(f) => fmt_number(*f),
        Data::String(s) => s.clone(),
        Data::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_owned(),
        Data::DateTime(d) => fmt_datetime(d.to_ymd_hms_milli(), d.is_duration(), d.as_f64()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => e.to_string(),
        Data::Empty => String::new(),
    }
}

fn worksheets(meta: &[calamine::Sheet]) -> Vec<(String, bool)> {
    meta.iter()
        .filter(|m| m.typ == SheetType::WorkSheet)
        .take(limits::MAX_SHEETS)
        .map(|m| (m.name.clone(), m.visible != SheetVisible::Visible))
        .collect()
}

fn finish(sheets: Vec<Sheet>) -> SheetOutput {
    let hidden_sheets = sheets.iter().filter(|s| s.hidden).map(|s| s.name.clone()).collect();
    SheetOutput { document: Document::Sheet { sheets }, hidden_sheets }
}

/// xlsx / xlsm: streams cells, so memory stays bounded by the display caps.
pub fn read_xlsx<R: Read + Seek>(reader: R, budget: &Budget) -> Result<SheetOutput> {
    let mut wb: Xlsx<_> = open_workbook_from_rs(BufReader::new(reader)).map_err(|_| DocError::Corrupt("xlsx"))?;
    let mut sheets = Vec::new();
    for (name, hidden) in worksheets(wb.sheets_metadata()) {
        let mut grid = GridBuilder::new();
        let mut ticker = Ticker::new(budget, 4096);
        let mut cells = wb.worksheet_cells_reader(&name).map_err(|_| DocError::Corrupt("xlsx sheet"))?;
        loop {
            ticker.tick()?;
            match cells.next_cell() {
                Ok(Some(cell)) => {
                    let (r, c) = cell.get_position();
                    if !grid.push(r, c, data_ref_text(cell.get_value())) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => return Err(DocError::Corrupt("xlsx cell")),
            }
        }
        drop(cells);
        sheets.push(grid.finish(name, hidden));
    }
    Ok(finish(sheets))
}

/// xlsb: also streamed.
pub fn read_xlsb<R: Read + Seek>(reader: R, budget: &Budget) -> Result<SheetOutput> {
    let mut wb: Xlsb<_> = open_workbook_from_rs(BufReader::new(reader)).map_err(|_| DocError::Corrupt("xlsb"))?;
    let mut sheets = Vec::new();
    for (name, hidden) in worksheets(wb.sheets_metadata()) {
        let mut grid = GridBuilder::new();
        let mut ticker = Ticker::new(budget, 4096);
        let mut cells = wb.worksheet_cells_reader(&name).map_err(|_| DocError::Corrupt("xlsb sheet"))?;
        loop {
            ticker.tick()?;
            match cells.next_cell() {
                Ok(Some(cell)) => {
                    let (r, c) = cell.get_position();
                    if !grid.push(r, c, data_ref_text(cell.get_value())) {
                        break;
                    }
                }
                Ok(None) => break,
                Err(_) => return Err(DocError::Corrupt("xlsb cell")),
            }
        }
        drop(cells);
        sheets.push(grid.finish(name, hidden));
    }
    Ok(finish(sheets))
}

fn from_ranges<RS, W>(wb: &mut W, budget: &Budget) -> Result<SheetOutput>
where
    RS: Read + Seek,
    W: Reader<RS>,
{
    let mut sheets = Vec::new();
    for (name, hidden) in worksheets(wb.sheets_metadata()) {
        budget.check()?;
        let range = wb.worksheet_range(&name).map_err(|_| DocError::Corrupt("sheet"))?;
        let (r0, c0) = range.start().unwrap_or((0, 0));
        let mut grid = GridBuilder::new();
        let mut ticker = Ticker::new(budget, 4096);
        'rows: for (ri, row) in range.rows().enumerate() {
            for (ci, v) in row.iter().enumerate() {
                ticker.tick()?;
                let r = r0.saturating_add(u32::try_from(ri).unwrap_or(u32::MAX));
                let c = c0.saturating_add(u32::try_from(ci).unwrap_or(u32::MAX));
                if !grid.push(r, c, data_text(v)) {
                    break 'rows;
                }
            }
        }
        sheets.push(grid.finish(name, hidden));
    }
    Ok(finish(sheets))
}

/// xls: only after `prescan::check_xls` has bounded the grid size.
pub fn read_xls<R: Read + Seek>(reader: R, budget: &Budget) -> Result<SheetOutput> {
    let mut wb: Xls<_> = open_workbook_from_rs(BufReader::new(reader)).map_err(|e| match e {
        calamine::XlsError::Password => DocError::Encrypted,
        _ => DocError::Corrupt("xls"),
    })?;
    from_ranges(&mut wb, budget)
}

/// ods: only after `prescan::check_ods` has bounded the grid size.
pub fn read_ods<R: Read + Seek>(reader: R, budget: &Budget) -> Result<SheetOutput> {
    let mut wb: Ods<_> = open_workbook_from_rs(BufReader::new(reader)).map_err(|_| DocError::Corrupt("ods"))?;
    from_ranges(&mut wb, budget)
}
