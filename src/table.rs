//! A tiny relational intermediate representation.
//!
//! Every report is a [`Table`]: a name, an ordered column list, and rows of
//! scalar [`Cell`]s. Keeping the cells strictly scalar is what lets TOON encode
//! each table in its compact tabular form — see `format::detect_tabular` notes.

use serde_json::Value;
use std::collections::BTreeMap;

/// A single scalar value. Deliberately has no composite variant.
#[derive(Clone, Debug, PartialEq)]
pub enum Cell {
    Null,
    Bool(bool),
    Int(i64),
    Num(f64),
    Str(String),
}

impl Cell {
    /// Rounds for display and demotes whole values to integers so no format
    /// shows a stray ".0". Non-finite values become [`Cell::Null`].
    ///
    /// Two decimals is the rule, but micronutrients arrive in quantities where
    /// that would round a real value away to nothing (selenium is measured in
    /// micrograms), so anything that would collapse to zero keeps four
    /// significant digits instead.
    pub fn num(value: f64) -> Cell {
        if !value.is_finite() {
            return Cell::Null;
        }
        let rounded = round(value, 2);
        let rounded = if rounded == 0.0 && value != 0.0 {
            significant(value, 4)
        } else {
            rounded
        };
        if rounded.fract() == 0.0 && rounded.abs() < i64::MAX as f64 {
            Cell::Int(rounded as i64)
        } else {
            Cell::Num(rounded)
        }
    }

    pub fn opt_num(value: Option<f64>) -> Cell {
        value.map_or(Cell::Null, Cell::num)
    }

    /// `None` becomes [`Cell::Null`]; use [`Cell::Str`] directly for a value
    /// that is genuinely the empty string.
    pub fn opt_str<S: Into<String>>(value: Option<S>) -> Cell {
        value.map_or(Cell::Null, |s| Cell::Str(s.into()))
    }

    /// Flattens a list into one scalar. A nested array would drop the whole
    /// table out of TOON's tabular encoding, so lists are joined instead.
    pub fn join<S: AsRef<str>>(items: &[S], separator: &str) -> Cell {
        if items.is_empty() {
            return Cell::Null;
        }
        Cell::Str(
            items
                .iter()
                .map(AsRef::as_ref)
                .collect::<Vec<_>>()
                .join(separator),
        )
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Cell::Null)
    }

    /// The CSV rendering. `Null` and `Str("")` both produce an empty field;
    /// JSON and TOON keep the two apart.
    pub fn to_csv_field(&self) -> String {
        match self {
            Cell::Null => String::new(),
            Cell::Bool(b) => b.to_string(),
            Cell::Int(i) => i.to_string(),
            Cell::Num(f) => f.to_string(),
            Cell::Str(s) => s.clone(),
        }
    }
}

fn round(value: f64, decimals: i32) -> f64 {
    let factor = 10f64.powi(decimals);
    (value * factor).round() / factor
}

fn significant(value: f64, digits: i32) -> f64 {
    let magnitude = value.abs().log10().floor() as i32;
    round(value, digits - 1 - magnitude)
}

impl From<bool> for Cell {
    fn from(v: bool) -> Cell {
        Cell::Bool(v)
    }
}

impl From<i64> for Cell {
    fn from(v: i64) -> Cell {
        Cell::Int(v)
    }
}

impl From<usize> for Cell {
    fn from(v: usize) -> Cell {
        Cell::Int(v as i64)
    }
}

impl From<f64> for Cell {
    fn from(v: f64) -> Cell {
        Cell::num(v)
    }
}

impl From<&str> for Cell {
    fn from(v: &str) -> Cell {
        Cell::Str(v.to_owned())
    }
}

impl From<String> for Cell {
    fn from(v: String) -> Cell {
        Cell::Str(v)
    }
}

impl<T: Into<Cell>> From<Option<T>> for Cell {
    fn from(v: Option<T>) -> Cell {
        v.map_or(Cell::Null, Into::into)
    }
}

/// A named, rectangular block of scalars.
#[derive(Clone, Debug)]
pub struct Table {
    pub name: &'static str,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

impl Table {
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Column names must not contain `.`: a TOON decoder configured with
    /// `PathExpansion::Safe` would expand a dotted key back into a nested
    /// object, silently reshaping the data on the way in.
    pub fn has_valid_columns(&self) -> bool {
        self.columns.iter().all(|c| !c.contains('.'))
    }
}

/// Accumulates rows against a fixed column list.
pub struct TableBuilder {
    name: &'static str,
    columns: Vec<String>,
    rows: Vec<Vec<Cell>>,
}

impl TableBuilder {
    pub fn new(name: &'static str, columns: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            name,
            columns: columns.into_iter().map(Into::into).collect(),
            rows: Vec::new(),
        }
    }

    pub fn push(&mut self, row: Vec<Cell>) {
        debug_assert_eq!(
            row.len(),
            self.columns.len(),
            "{}: row has {} cells but the table has {} columns",
            self.name,
            row.len(),
            self.columns.len()
        );
        self.rows.push(row);
    }

    pub fn columns(&self) -> &[String] {
        &self.columns
    }

    pub fn finish(self) -> Table {
        Table {
            name: self.name,
            columns: self.columns,
            rows: self.rows,
        }
    }
}

/// Flattens a JSON array of objects into a table for endpoints whose shape we
/// do not model. Columns are the union of top-level keys in first-seen order;
/// nested values are JSON-stringified rather than dropped, so a field YAZIO
/// adds later still reaches the export.
pub fn from_json_array(name: &'static str, values: &[Value]) -> Table {
    let mut keys: Vec<&str> = Vec::new();
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for value in values {
        if let Value::Object(map) = value {
            for key in map.keys() {
                seen.entry(key.as_str()).or_insert_with(|| {
                    keys.push(key.as_str());
                    keys.len() - 1
                });
            }
        }
    }

    let columns: Vec<String> = keys.iter().map(|k| k.replace('.', "_")).collect();
    let mut builder = TableBuilder::new(name, columns);
    for value in values {
        let Value::Object(map) = value else {
            continue;
        };
        let cells = keys
            .iter()
            .map(|key| cell_from_json(map.get(*key)))
            .collect();
        builder.push(cells);
    }
    builder.finish()
}

fn cell_from_json(value: Option<&Value>) -> Cell {
    match value {
        None | Some(Value::Null) => Cell::Null,
        Some(Value::Bool(b)) => Cell::Bool(*b),
        Some(Value::Number(n)) => n.as_f64().map_or(Cell::Null, Cell::num),
        Some(Value::String(s)) => Cell::Str(s.clone()),
        Some(other) => Cell::Str(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn num_rounds_to_two_decimals_and_demotes_whole_values() {
        assert_eq!(Cell::num(200.0), Cell::Int(200));
        assert_eq!(Cell::num(216.7231), Cell::Num(216.72));
        assert_eq!(Cell::num(-0.5), Cell::Num(-0.5));
    }

    #[test]
    fn num_keeps_precision_that_two_decimals_would_destroy() {
        // selenium, in micrograms: 2dp would report zero
        assert_eq!(Cell::num(0.0000074), Cell::Num(0.0000074));
        assert_eq!(Cell::num(0.00012345), Cell::Num(0.0001235));
        assert_eq!(Cell::num(0.0), Cell::Int(0));
    }

    #[test]
    fn num_maps_non_finite_to_null() {
        assert_eq!(Cell::num(f64::NAN), Cell::Null);
        assert_eq!(Cell::num(f64::INFINITY), Cell::Null);
    }

    #[test]
    fn join_flattens_lists_and_nulls_empties() {
        assert_eq!(Cell::join(&["a", "b"], ";"), Cell::Str("a;b".into()));
        assert_eq!(Cell::join::<&str>(&[], ";"), Cell::Null);
    }

    #[test]
    fn from_json_array_unions_keys_and_stringifies_nesting() {
        let values = vec![
            serde_json::json!({ "a": 1, "b": "x" }),
            serde_json::json!({ "a": 2, "c": [1, 2] }),
        ];
        let table = from_json_array("t", &values);
        assert_eq!(table.columns, ["a", "b", "c"]);
        assert_eq!(
            table.rows[0],
            [Cell::Int(1), Cell::Str("x".into()), Cell::Null]
        );
        assert_eq!(
            table.rows[1],
            [Cell::Int(2), Cell::Null, Cell::Str("[1,2]".into())]
        );
    }
}
