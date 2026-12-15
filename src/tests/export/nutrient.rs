use super::*;
use std::collections::HashSet;

#[test]
fn registry_keys_and_columns_are_unique_and_dot_free() {
    let keys: HashSet<_> = NUTRIENTS.iter().map(|n| n.api_key).collect();
    let columns: HashSet<_> = NUTRIENTS.iter().map(|n| n.column).collect();
    assert_eq!(keys.len(), NUTRIENTS.len(), "duplicate api_key");
    assert_eq!(columns.len(), NUTRIENTS.len(), "duplicate column");
    assert!(NUTRIENTS.iter().all(|n| !n.column.contains('.')));
}

fn map(pairs: &[(&str, f64)]) -> Nutrients {
    Nutrients::from_pairs(pairs)
}

#[test]
fn from_map_scales_and_drops_unknown_keys() {
    let vec = NutrientVec::from_map(
        &map(&[("nutrient.carb", 0.5), ("nutrient.bogus", 1.0)]),
        100.0,
    );
    assert_eq!(vec.get(index_of("nutrient.carb").unwrap()), Some(50.0));
    assert_eq!(vec.indices().count(), 1);
    assert_eq!(
        NutrientVec::unknown_keys(&map(&[("nutrient.bogus", 1.0)])),
        ["nutrient.bogus"]
    );
}

#[test]
fn add_scaled_treats_absent_keys_as_zero() {
    let mut total = NutrientVec::from_map(&map(&[("nutrient.carb", 2.0)]), 1.0);
    total.add_scaled(
        &NutrientVec::from_map(&map(&[("nutrient.carb", 1.0), ("nutrient.fat", 3.0)]), 1.0),
        2.0,
    );
    assert_eq!(total.get(index_of("nutrient.carb").unwrap()), Some(4.0));
    assert_eq!(total.get(index_of("nutrient.fat").unwrap()), Some(6.0));
}

#[test]
fn only_observed_nutrients_earn_a_column_and_stay_in_canonical_order() {
    let mut builder = NutrientTableBuilder::new("t", ["date"], &["energy.energy"]);
    // deliberately out of canonical order, and includes a skipped key
    builder.push(
        vec![Cell::Str("d1".into())],
        NutrientVec::from_map(
            &map(&[
                ("mineral.iron", 0.0342),
                ("energy.energy", 22.0),
                ("nutrient.carb", 6.1),
            ]),
            1.0,
        ),
    );
    builder.push(
        vec![Cell::Str("d2".into())],
        NutrientVec::from_map(&map(&[("nutrient.carb", 1.0)]), 1.0),
    );
    let table = builder.finish();
    assert_eq!(table.columns, ["date", "carbs_g", "iron_mg"]);
    // iron converted g -> mg; absent on the second row, so null not zero
    assert_eq!(table.rows[0][2], Cell::num(34.2));
    assert_eq!(table.rows[1][2], Cell::Null);
}

#[test]
fn a_tracked_zero_still_earns_a_column() {
    let mut builder = NutrientTableBuilder::new("t", ["date"], &[]);
    builder.push(
        vec![Cell::Str("d".into())],
        NutrientVec::from_map(&map(&[("nutrient.carb", 0.0)]), 1.0),
    );
    let table = builder.finish();
    assert_eq!(table.columns, ["date", "carbs_g"]);
    assert_eq!(table.rows[0][1], Cell::Int(0));
}
