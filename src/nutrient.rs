//! The nutrient key registry, and the machinery for emitting only the nutrient
//! columns an account actually uses.
//!
//! YAZIO reports every nutrient as **grams per one base unit** (and energy as
//! kcal per base unit). Verified against `Spinat (Blattspinat), frisch`, whose
//! `mineral.potassium` of `0.00554` per gram is 554 mg/100 g, matching
//! reference tables. So the `factor` below is purely a display conversion into
//! the unit each nutrient is conventionally quoted in.
//!
//! Absent keys are *omitted* by the API rather than sent as `0.0` — an
//! own-brand product carries 7 keys where a curated database entry carries 39 —
//! so "appears in at least one source map" is a meaningful pruning rule, and it
//! keeps a tracked `0.0` (olive oil really has no carbohydrate) distinct from
//! an untracked nutrient.

use crate::model::Nutrients;
use crate::table::{Cell, Table, TableBuilder};
use std::collections::BTreeSet;

pub struct NutrientKey {
    pub api_key: &'static str,
    pub column: &'static str,
    /// Multiplier from the raw gram value into the display unit.
    pub factor: f64,
}

const MG: f64 = 1_000.0;
const UG: f64 = 1_000_000.0;

/// Every nutrient YAZIO knows about, in the order columns should appear:
/// energy, macros, fats, other nutrients, vitamins, then minerals.
pub const NUTRIENTS: [NutrientKey; 54] = [
    NutrientKey {
        api_key: "energy.energy",
        column: "energy_kcal",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.carb",
        column: "carbs_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.protein",
        column: "protein_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.fat",
        column: "fat_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.saturated",
        column: "saturated_fat_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.monounsaturated",
        column: "monounsaturated_fat_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.polyunsaturated",
        column: "polyunsaturated_fat_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.transfat",
        column: "trans_fat_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.cholesterol",
        column: "cholesterol_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "nutrient.dietaryfiber",
        column: "fiber_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.sugar",
        column: "sugar_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.addedsugar",
        column: "added_sugar_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.salt",
        column: "salt_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.sodium",
        column: "sodium_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "nutrient.water",
        column: "water_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "nutrient.alcohol",
        column: "alcohol_g",
        factor: 1.0,
    },
    NutrientKey {
        api_key: "vitamin.a",
        column: "vitamin_a_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "vitamin.b1",
        column: "vitamin_b1_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.b2",
        column: "vitamin_b2_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.b3",
        column: "vitamin_b3_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.b5",
        column: "vitamin_b5_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.b6",
        column: "vitamin_b6_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.b7",
        column: "vitamin_b7_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "vitamin.b11",
        column: "folate_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "vitamin.b12",
        column: "vitamin_b12_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "vitamin.c",
        column: "vitamin_c_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.d",
        column: "vitamin_d_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "vitamin.e",
        column: "vitamin_e_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "vitamin.k",
        column: "vitamin_k_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.calcium",
        column: "calcium_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.iron",
        column: "iron_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.magnesium",
        column: "magnesium_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.phosphorus",
        column: "phosphorus_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.potassium",
        column: "potassium_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.zinc",
        column: "zinc_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.copper",
        column: "copper_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.manganese",
        column: "manganese_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.selenium",
        column: "selenium_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.iodine",
        column: "iodine_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.chlorine",
        column: "chlorine_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.sulfur",
        column: "sulfur_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.fluoride",
        column: "fluoride_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.fluorine",
        column: "fluorine_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.biotin",
        column: "biotin_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.choline",
        column: "choline_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.chrome",
        column: "chromium_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.cobalt",
        column: "cobalt_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.molybdenum",
        column: "molybdenum_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.boron",
        column: "boron_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.silicon",
        column: "silicon_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.arsenic",
        column: "arsenic_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.rubidium",
        column: "rubidium_ug",
        factor: UG,
    },
    NutrientKey {
        api_key: "mineral.tin",
        column: "tin_mg",
        factor: MG,
    },
    NutrientKey {
        api_key: "mineral.vanadium",
        column: "vanadium_ug",
        factor: UG,
    },
];

pub fn index_of(api_key: &str) -> Option<u8> {
    NUTRIENTS
        .iter()
        .position(|n| n.api_key == api_key)
        .map(|i| i as u8)
}

/// The nutrients of one item, as raw gram values keyed by index into
/// [`NUTRIENTS`]. Sparse because a typical product populates 7 of 54 keys.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NutrientVec(Vec<(u8, f64)>);

impl NutrientVec {
    /// `scale` multiplies every value — the amount consumed, for a product
    /// whose nutrients are quoted per base unit.
    pub fn from_map(map: &Nutrients, scale: f64) -> Self {
        let mut values: Vec<(u8, f64)> = map
            .iter()
            .filter(|(_, v)| v.is_finite())
            .filter_map(|(key, value)| index_of(key).map(|i| (i, value * scale)))
            .collect();
        values.sort_by_key(|(i, _)| *i);
        NutrientVec(values)
    }

    /// Keys in a source map that [`NUTRIENTS`] does not know about. These are
    /// dropped from the export, so callers surface them as a warning.
    pub fn unknown_keys(map: &Nutrients) -> Vec<String> {
        map.iter()
            .map(|(key, _)| key)
            .filter(|key| index_of(key).is_none())
            .map(str::to_owned)
            .collect()
    }

    /// Adds `other * scale` into `self`. A key absent from one side counts as
    /// zero, which is what a running total wants.
    pub fn add_scaled(&mut self, other: &NutrientVec, scale: f64) {
        for (index, value) in &other.0 {
            match self.0.binary_search_by_key(index, |(i, _)| *i) {
                Ok(at) => self.0[at].1 += value * scale,
                Err(at) => self.0.insert(at, (*index, value * scale)),
            }
        }
    }

    pub fn get(&self, index: u8) -> Option<f64> {
        self.0
            .binary_search_by_key(&index, |(i, _)| *i)
            .ok()
            .map(|at| self.0[at].1)
    }

    pub fn indices(&self) -> impl Iterator<Item = u8> + '_ {
        self.0.iter().map(|(i, _)| *i)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A table whose trailing columns are the nutrients that actually turned up.
///
/// Observation happens on `push` and expansion on `finish`, so the emitted
/// column set is exactly the observed one — a nutrient can never earn a column
/// from a product that was fetched but never eaten.
pub struct NutrientTableBuilder {
    name: &'static str,
    base_columns: Vec<String>,
    /// Nutrients already covered by a base column, so excluded from the
    /// dynamic set.
    skip: BTreeSet<u8>,
    observed: BTreeSet<u8>,
    rows: Vec<(Vec<Cell>, NutrientVec)>,
}

impl NutrientTableBuilder {
    pub fn new(
        name: &'static str,
        base_columns: impl IntoIterator<Item = impl Into<String>>,
        skip: &[&str],
    ) -> Self {
        Self {
            name,
            base_columns: base_columns.into_iter().map(Into::into).collect(),
            skip: skip.iter().filter_map(|k| index_of(k)).collect(),
            observed: BTreeSet::new(),
            rows: Vec::new(),
        }
    }

    pub fn push(&mut self, base: Vec<Cell>, nutrients: NutrientVec) {
        debug_assert_eq!(base.len(), self.base_columns.len());
        self.observed
            .extend(nutrients.indices().filter(|i| !self.skip.contains(i)));
        self.rows.push((base, nutrients));
    }

    pub fn finish(self) -> Table {
        let dynamic: Vec<u8> = self.observed.into_iter().collect();
        let columns = self.base_columns.iter().cloned().chain(
            dynamic
                .iter()
                .map(|&i| NUTRIENTS[i as usize].column.to_owned()),
        );

        let mut builder = TableBuilder::new(self.name, columns);
        for (mut cells, nutrients) in self.rows {
            cells.extend(dynamic.iter().map(|&i| {
                Cell::opt_num(nutrients.get(i).map(|v| v * NUTRIENTS[i as usize].factor))
            }));
            builder.push(cells);
        }
        builder.finish()
    }
}

#[cfg(test)]
mod tests {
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
}
