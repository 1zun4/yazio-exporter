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
