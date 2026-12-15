use super::*;
use crate::table::TableBuilder;
use rstest::rstest;

fn sample() -> Table {
    let mut builder = TableBuilder::new("sample", ["date", "meal", "energy_kcal", "note"]);
    builder.push(vec![
        Cell::Str("2026-05-01".into()),
        Cell::Str("dinner".into()),
        Cell::Int(200),
        Cell::Null,
    ]);
    builder.push(vec![
        Cell::Str("2026-05-02".into()),
        Cell::Str("lunch".into()),
        Cell::Num(150.5),
        Cell::Bool(true),
    ]);
    builder.finish()
}

#[test]
fn csv_writes_header_then_rows() {
    assert_eq!(
        Format::Csv.encode_table(&sample()).unwrap(),
        "date,meal,energy_kcal,note\n2026-05-01,dinner,200,\n2026-05-02,lunch,150.5,true\n"
    );
}

#[test]
fn csv_writes_a_header_even_with_no_rows() {
    let table = TableBuilder::new("empty", ["a", "b"]).finish();
    assert_eq!(Format::Csv.encode_table(&table).unwrap(), "a,b\n");
}

#[test]
fn json_keeps_columns_in_order() {
    let json = Format::Json.encode_table(&sample()).unwrap();
    let first = json.find("\"date\"").unwrap();
    let second = json.find("\"meal\"").unwrap();
    let third = json.find("\"energy_kcal\"").unwrap();
    assert!(
        first < second && second < third,
        "columns reordered: {json}"
    );
    assert!(json.contains("\"note\": null"));
}

/// The load-bearing test: if serde_toon2 ever stops recognising our rows as
/// tabular it degrades to a much larger nested form, silently. Assert the
/// exact string so that change fails the build.
#[test]
fn toon_uses_the_tabular_form() {
    assert_eq!(
        Format::Toon.encode_table(&sample()).unwrap(),
        "[2]{date,meal,energy_kcal,note}:\n  \
             2026-05-01,dinner,200,null\n  \
             2026-05-02,lunch,150.5,true"
    );
}

#[test]
fn toon_bundle_nests_a_tabular_block_per_table() {
    let toon = Format::Toon.encode_bundle(&[sample()]).unwrap();
    assert!(
        toon.starts_with("sample[2]{date,meal,energy_kcal,note}:"),
        "bundle is not tabular: {toon}"
    );
}

#[rstest]
#[case(Format::Csv, Layout::Auto, (true,false))]
#[case(Format::Csv, Layout::Files, (true,false))]
#[case(Format::Csv, Layout::Bundle, (true,false))]
#[case(Format::Csv, Layout::Both, (true,false))]
#[case(Format::Json, Layout::Auto, (false,true))]
#[case(Format::Json, Layout::Files, (true,false))]
#[case(Format::Json, Layout::Bundle, (false,true))]
#[case(Format::Json, Layout::Both, (true,true))]
#[case(Format::Toon, Layout::Auto, (false,true))]
#[case(Format::Toon, Layout::Files, (true,false))]
#[case(Format::Toon, Layout::Bundle, (false,true))]
#[case(Format::Toon, Layout::Both, (true,true))]
fn output_layout(#[case] format: Format, #[case] layout: Layout, #[case] expected: (bool, bool)) {
    assert_eq!(format.resolve(layout), expected);
}
