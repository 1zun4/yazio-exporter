//! Encoding tables to CSV, JSON and TOON.
//!
//! JSON and TOON share one `Serialize` implementation. It streams each row as a
//! map in column order rather than building an intermediate value, because
//! `serde_json::Map` is a `BTreeMap` by default and would alphabetise the
//! columns.
//!
//! The TOON encoder only uses its compact tabular form — `name[N]{a,b,c}:` —
//! when every element of an array is an object whose values are all scalars and
//! whose key set matches the first element's. [`Table`] satisfies all three by
//! construction: cells are scalar-only and every row carries every column.

use crate::error::{Error, Result};
use crate::table::{Cell, Table};
use clap::ValueEnum;
use csv::{Terminator, WriterBuilder};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};
use serde_json::to_writer_pretty;
use serde_toon2::to_writer;
use std::io::Write;
use std::result;

#[derive(Clone, Copy, PartialEq, Eq, Debug, ValueEnum)]
pub enum Format {
    Csv,
    Json,
    Toon,
}

/// How the tables are spread across files.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, ValueEnum)]
pub enum Layout {
    /// One file per table for CSV, a single bundled document for JSON and TOON.
    #[default]
    Auto,
    /// One file per table, for every format.
    Files,
    /// A single bundled document. CSV cannot bundle and falls back to `Files`.
    Bundle,
    Both,
}

impl Format {
    pub fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Json => "json",
            Format::Toon => "toon",
        }
    }

    /// CSV has no honest single-file representation of heterogeneous schemas.
    pub fn supports_bundle(self) -> bool {
        !matches!(self, Format::Csv)
    }

    /// Whether this format writes per-table files, bundle files, or both.
    pub fn resolve(self, layout: Layout) -> (bool, bool) {
        match layout {
            Layout::Auto => (!self.supports_bundle(), self.supports_bundle()),
            Layout::Files => (true, false),
            Layout::Bundle if self.supports_bundle() => (false, true),
            Layout::Bundle => (true, false),
            Layout::Both => (true, self.supports_bundle()),
        }
    }

    pub fn write_table<W: Write>(self, writer: W, table: &Table) -> Result<()> {
        match self {
            Format::Csv => write_csv(writer, table),
            Format::Json => Ok(to_writer_pretty(writer, &SerTable(table))?),
            Format::Toon => Ok(to_writer(writer, &SerTable(table))?),
        }
    }

    pub fn write_bundle<W: Write>(self, writer: W, tables: &[Table]) -> Result<()> {
        match self {
            Format::Csv => Err(Error::CsvBundle),
            Format::Json => Ok(to_writer_pretty(writer, &SerBundle(tables))?),
            Format::Toon => Ok(to_writer(writer, &SerBundle(tables))?),
        }
    }

    /// Convenience for tests and library callers; the writer form avoids
    /// materialising several megabytes for a full-history export.
    pub fn encode_table(self, table: &Table) -> Result<String> {
        let mut out = Vec::new();
        self.write_table(&mut out, table)?;
        Ok(String::from_utf8(out).expect("encoded output is valid utf-8"))
    }

    pub fn encode_bundle(self, tables: &[Table]) -> Result<String> {
        let mut out = Vec::new();
        self.write_bundle(&mut out, tables)?;
        Ok(String::from_utf8(out).expect("encoded output is valid utf-8"))
    }
}

fn write_csv<W: Write>(writer: W, table: &Table) -> Result<()> {
    let mut csv = WriterBuilder::new()
        .terminator(Terminator::Any(b'\n'))
        .from_writer(writer);
    csv.write_record(&table.columns)?;
    for row in &table.rows {
        csv.write_record(row.iter().map(Cell::to_csv_field))?;
    }
    csv.flush()?;
    Ok(())
}

impl Serialize for Cell {
    fn serialize<S: Serializer>(&self, serializer: S) -> result::Result<S::Ok, S::Error> {
        match self {
            Cell::Null => serializer.serialize_none(),
            Cell::Bool(b) => serializer.serialize_bool(*b),
            Cell::Int(i) => serializer.serialize_i64(*i),
            Cell::Num(f) => serializer.serialize_f64(*f),
            Cell::Str(s) => serializer.serialize_str(s),
        }
    }
}

struct SerRow<'a> {
    columns: &'a [String],
    row: &'a [Cell],
}

impl Serialize for SerRow<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.columns.len()))?;
        for (column, cell) in self.columns.iter().zip(self.row) {
            map.serialize_entry(column, cell)?;
        }
        map.end()
    }
}

struct SerTable<'a>(&'a Table);

impl Serialize for SerTable<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> result::Result<S::Ok, S::Error> {
        let mut seq = serializer.serialize_seq(Some(self.0.rows.len()))?;
        for row in &self.0.rows {
            seq.serialize_element(&SerRow {
                columns: &self.0.columns,
                row,
            })?;
        }
        seq.end()
    }
}

struct SerBundle<'a>(&'a [Table]);

impl Serialize for SerBundle<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for table in self.0 {
            map.serialize_entry(table.name, &SerTable(table))?;
        }
        map.end()
    }
}

#[cfg(test)]
#[path = "../tests/table/format.rs"]
mod tests;
