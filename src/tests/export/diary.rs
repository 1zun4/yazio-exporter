use super::*;
use crate::Format;
use crate::export::date_range;
use crate::model::Nutrients;

fn entry(date: &str, meal: &str, energy: f64) -> NutritionRow {
    NutritionRow {
        date: date.into(),
        logged_at: String::new(),
        meal: meal.into(),
        entry_id: None,
        source_id: None,
        ai_generated: None,
        product: String::new(),
        producer: String::new(),
        kind: "product",
        amount: None,
        serving: String::new(),
        serving_quantity: None,
        nutrients: NutrientVec::from_map(&Nutrients::from_pairs(&[("energy.energy", energy)]), 1.0),
    }
}

#[test]
fn meal_rows_sort_and_sum_per_meal() {
    let entries = [
        entry("2026-05-01", "lunch", 100.0),
        entry("2026-05-01", "lunch", 50.0),
        entry("2026-05-01", "dinner", 200.0),
    ];
    assert_eq!(
        Format::Csv.encode_table(&meal_rows(&entries)).unwrap(),
        "date,meal,entry_count,energy_kcal\n\
             2026-05-01,dinner,1,200\n\
             2026-05-01,lunch,2,150\n"
    );
}

#[test]
fn nutrition_log_only_carries_nutrients_that_were_logged() {
    let mut with_fibre = entry("2026-05-01", "lunch", 10.0);
    with_fibre.nutrients = NutrientVec::from_map(
        &Nutrients::from_pairs(&[("energy.energy", 10.0), ("nutrient.dietaryfiber", 2.0)]),
        1.0,
    );
    let table = nutrition_table(&[entry("2026-05-01", "lunch", 5.0), with_fibre]);
    let base = NUTRITION_COLUMNS.len();
    assert_eq!(&table.columns[base..], ["energy_kcal", "fiber_g"]);
    // absent on the first entry: null, not a fabricated zero
    assert_eq!(table.rows[0][base + 1], Cell::Null);
    assert_eq!(table.rows[1][base + 1], Cell::Int(2));
}

#[test]
fn each_format_encodes_rows() {
    let meals = meal_rows(&[entry("2026-05-01", "dinner", 200.0)]);
    for format in [Format::Csv, Format::Json, Format::Toon] {
        let out = format.encode_table(&meals).unwrap();
        assert!(
            out.contains("dinner"),
            "{} missing data: {out}",
            format.extension()
        );
        assert!(
            out.contains("200"),
            "{} missing value: {out}",
            format.extension()
        );
    }
}

#[test]
fn no_column_name_contains_a_dot() {
    // a dotted key would be re-expanded into a nested object by a TOON
    // decoder running PathExpansion::Safe
    let tables = [
        nutrition_table(&[entry("2026-05-01", "lunch", 1.0)]),
        meal_rows(&[entry("2026-05-01", "lunch", 1.0)]),
        daily_rows(
            &[],
            &[],
            &[],
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        ),
    ];
    for table in tables {
        assert!(
            table.has_valid_columns(),
            "{} has a dotted column",
            table.name
        );
    }
}

#[test]
fn date_range_is_inclusive_and_crosses_month_and_leap_boundaries() {
    assert_eq!(
        date_range("9999-12-31", "9999-12-31").unwrap(),
        ["9999-12-31"]
    );
    assert_eq!(
        date_range("2026-05-01", "2026-05-01").unwrap(),
        ["2026-05-01"]
    );
    assert_eq!(
        date_range("2026-01-30", "2026-02-02").unwrap(),
        ["2026-01-30", "2026-01-31", "2026-02-01", "2026-02-02"]
    );
    assert_eq!(date_range("2024-02-28", "2024-03-01").unwrap().len(), 3);
    assert!(date_range("2026-05-02", "2026-05-01").unwrap().is_empty());
}

#[test]
fn every_day_in_the_range_gets_a_row_even_with_nothing_logged() {
    let logged = DailyNutrients {
        date: "2026-05-02".into(),
        energy: 100.0,
        carb: 1.0,
        protein: 2.0,
        fat: 3.0,
        energy_goal: 2000.0,
    };
    let dates = date_range("2026-05-01", "2026-05-03").unwrap();
    let table = daily_rows(
        &dates,
        &[logged],
        &[],
        &HashMap::new(),
        &HashMap::new(),
        &HashMap::new(),
    );
    assert_eq!(table.rows.len(), 3);
    // the untouched days are null rather than a fabricated zero
    assert_eq!(table.rows[0][1], Cell::Null);
    assert_eq!(table.rows[1][1], Cell::Int(100));
    assert_eq!(table.rows[2][1], Cell::Null);
}
