use super::*;

#[test]
fn http_failures_carry_their_status() {
    let mut warnings = Warnings::default();
    warnings.record(
        "Products",
        "abc",
        &Error::Api {
            endpoint: "product",
            status: 500,
        },
    );
    let table = warnings.into_table();
    assert_eq!(table.rows.len(), 1);
    assert_eq!(table.rows[0][1], Cell::Str("product".into()));
    assert_eq!(table.rows[0][3], Cell::Str("http".into()));
    assert_eq!(table.rows[0][4], Cell::Int(500));
}

#[test]
fn tables_table_preserves_the_schema_of_an_empty_table() {
    let empty = TableBuilder::new("weight", ["date", "weight_kg"]).finish();
    let index = tables_table(&[empty]);
    assert_eq!(index.rows[0][1], Cell::Int(0));
    assert_eq!(index.rows[0][2], Cell::Str("date;weight_kg".into()));
}
