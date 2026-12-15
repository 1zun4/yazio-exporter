use crate::fetch::Warnings;
use crate::model::{
    ConsumedItems, ConsumedProduct, DailyNutrients, ExerciseSummary, Exercises, Product, Recipe,
    RecipePortion, SimpleProduct, Water,
};
use crate::nutrient::{NutrientTableBuilder, NutrientVec, index_of};
use crate::table::{Cell, Table, TableBuilder};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// An intermediate per-entry row. Kept as a struct rather than built straight
/// into a [`Table`] because `daily_summary` and `meal_summary` aggregate over
/// it.
pub(super) struct NutritionRow {
    date: String,
    logged_at: String,
    meal: String,
    /// The diary entry's own id, which is what YAZIO keys deletions on.
    entry_id: Option<String>,
    /// The product or recipe the entry references, if any.
    source_id: Option<String>,
    product: String,
    producer: String,
    kind: &'static str,
    amount: Option<f64>,
    serving: String,
    serving_quantity: Option<f64>,
    /// Only meaningful for quick-added entries.
    ai_generated: Option<bool>,
    /// Totals for this entry, already multiplied out by the amount consumed.
    nutrients: NutrientVec,
}

const NUTRITION_COLUMNS: [&str; 12] = [
    "date",
    "logged_at",
    "meal",
    "entry_id",
    "source_id",
    "product",
    "producer",
    "type",
    "amount",
    "serving",
    "serving_quantity",
    "ai_generated",
];

pub(super) fn nutrition_table(entries: &[NutritionRow]) -> Table {
    let mut builder = NutrientTableBuilder::new("nutrition_log", NUTRITION_COLUMNS, &[]);
    for row in entries {
        builder.push(
            vec![
                Cell::Str(row.date.clone()),
                Cell::Str(row.logged_at.clone()),
                Cell::Str(row.meal.clone()),
                Cell::opt_str(row.entry_id.clone()),
                Cell::opt_str(row.source_id.clone()),
                Cell::Str(row.product.clone()),
                Cell::Str(row.producer.clone()),
                Cell::Str(row.kind.to_owned()),
                Cell::opt_num(row.amount),
                Cell::Str(row.serving.clone()),
                Cell::opt_num(row.serving_quantity),
                Cell::from(row.ai_generated),
            ],
            row.nutrients.clone(),
        );
    }
    builder.finish()
}

pub(super) fn nutrition_entries(
    dates: &[String],
    consumed: &HashMap<String, ConsumedItems>,
    products: &HashMap<String, Product>,
    recipes: &HashMap<String, Recipe>,
    warnings: &mut Warnings,
) -> Vec<NutritionRow> {
    let mut rows = Vec::new();
    let mut unknown_nutrients: BTreeSet<String> = BTreeSet::new();
    let mut unknown_fields: BTreeSet<String> = BTreeSet::new();
    let mut unknown_collections: BTreeSet<String> = BTreeSet::new();

    for product in products.values() {
        unknown_nutrients.extend(NutrientVec::unknown_keys(&product.nutrients));
    }
    for recipe in recipes.values() {
        unknown_nutrients.extend(NutrientVec::unknown_keys(&recipe.nutrients));
    }

    for date in dates {
        let Some(items) = consumed.get(date) else {
            continue;
        };
        for entry in &items.products {
            rows.push(product_row(date, entry, products.get(&entry.product_id)));
        }
        unknown_collections.extend(items.unknown_collections().map(str::to_owned));
        for entry in &items.simple_products {
            unknown_nutrients.extend(NutrientVec::unknown_keys(&entry.nutrients));
            for (key, value) in &entry.extra {
                if key != "type" || value != "simple_product" {
                    unknown_fields.insert(key.clone());
                }
            }
            rows.push(simple_row(date, entry));
        }
        for entry in &items.recipe_portions {
            rows.push(recipe_row(date, entry, recipes.get(&entry.recipe_id)));
        }
    }

    // Surfacing these turns "the exporter quietly drops things it doesn't
    // recognise" into a fact you can act on.
    if !unknown_nutrients.is_empty() {
        warnings.note(
            "Food logs",
            "",
            format!(
                "{} unrecognised nutrient key(s) dropped: {}",
                unknown_nutrients.len(),
                unknown_nutrients
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    if !unknown_collections.is_empty() {
        warnings.note(
            "Food logs",
            "",
            format!(
                "diary days carry unmodelled entry collection(s), whose contents are \
             NOT in this export: {}",
                unknown_collections
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    if !unknown_fields.is_empty() {
        warnings.note(
            "Food logs",
            "",
            format!(
                "quick-added entries carry unmodelled field(s): {}",
                unknown_fields
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        );
    }
    rows
}

fn product_row(date: &str, entry: &ConsumedProduct, product: Option<&Product>) -> NutritionRow {
    // product nutrients are quoted per one base unit, so `amount` scales them
    let nutrients = product.map_or_else(NutrientVec::default, |p| {
        NutrientVec::from_map(&p.nutrients, entry.amount)
    });
    NutritionRow {
        date: date.to_owned(),
        logged_at: entry.date.clone(),
        meal: entry.daytime.clone(),
        entry_id: entry.id.clone(),
        source_id: Some(entry.product_id.clone()),
        ai_generated: None,
        product: product
            .and_then(|p| p.name.clone())
            .unwrap_or_else(|| format!("Unknown ({})", entry.product_id)),
        producer: product.and_then(|p| p.producer.clone()).unwrap_or_default(),
        kind: "product",
        amount: Some(entry.amount),
        serving: entry.serving.clone().unwrap_or_default(),
        serving_quantity: entry.serving_quantity,
        nutrients,
    }
}

fn simple_row(date: &str, entry: &SimpleProduct) -> NutritionRow {
    NutritionRow {
        date: date.to_owned(),
        logged_at: entry.date.clone(),
        meal: entry.daytime.clone(),
        entry_id: entry.id.clone(),
        source_id: None,
        ai_generated: entry.is_ai_generated,
        product: entry
            .name
            .clone()
            .unwrap_or_else(|| "Quick added".to_owned()),
        producer: String::new(),
        kind: "simple_product",
        // a quick-added entry's nutrients are already the total: there is no
        // base unit to scale by, so an amount would be a fiction
        amount: None,
        serving: String::new(),
        serving_quantity: None,
        nutrients: NutrientVec::from_map(&entry.nutrients, 1.0),
    }
}

fn recipe_row(date: &str, entry: &RecipePortion, recipe: Option<&Recipe>) -> NutritionRow {
    // a recipe's nutrients are quoted per portion, so the portion count scales
    // them directly
    let nutrients = recipe.map_or_else(NutrientVec::default, |r| {
        NutrientVec::from_map(&r.nutrients, entry.portion_count)
    });
    NutritionRow {
        date: date.to_owned(),
        logged_at: entry.date.clone(),
        meal: entry.daytime.clone(),
        entry_id: entry.id.clone(),
        source_id: Some(entry.recipe_id.clone()),
        ai_generated: None,
        product: recipe
            .and_then(|r| r.name.clone())
            .unwrap_or_else(|| format!("Recipe ({})", entry.recipe_id)),
        producer: String::new(),
        kind: "recipe_portion",
        amount: Some(entry.portion_count),
        serving: "portion".to_owned(),
        serving_quantity: Some(entry.portion_count),
        nutrients,
    }
}

pub(super) fn recipe_tables(recipes: &HashMap<String, Recipe>) -> (Table, Table, Table) {
    let mut meta = NutrientTableBuilder::new(
        "recipes",
        [
            "recipe_id",
            "name",
            "locale",
            "portion_count",
            "is_yazio_recipe",
            "is_pro_recipe",
            "ingredient_count",
        ],
        &[],
    );
    let mut ingredients = TableBuilder::new(
        "recipe_ingredients",
        [
            "recipe_id",
            "position",
            "product_id",
            "name",
            "producer",
            "amount",
            "base_unit",
            "serving",
            "serving_quantity",
            "note",
        ],
    );
    let mut steps = TableBuilder::new("recipe_instructions", ["recipe_id", "step", "text"]);

    // sorted so a re-run of the same range produces the same file
    let mut ids: Vec<&String> = recipes.keys().collect();
    ids.sort();
    for id in ids {
        let recipe = &recipes[id];
        meta.push(
            vec![
                Cell::Str(id.clone()),
                Cell::opt_str(recipe.name.clone()),
                Cell::opt_str(recipe.locale.clone()),
                Cell::num(recipe.portion_count),
                Cell::Bool(recipe.is_yazio_recipe),
                Cell::Bool(recipe.is_pro_recipe),
                Cell::from(recipe.servings.len()),
            ],
            // per portion, matching how the API reports them
            NutrientVec::from_map(&recipe.nutrients, 1.0),
        );
        for (position, serving) in recipe.servings.iter().enumerate() {
            ingredients.push(vec![
                Cell::Str(id.clone()),
                Cell::from(position + 1),
                Cell::opt_str(serving.product_id.clone()),
                Cell::opt_str(serving.name.clone()),
                Cell::opt_str(serving.producer.clone()),
                Cell::num(serving.amount),
                Cell::opt_str(serving.base_unit.clone()),
                Cell::opt_str(serving.serving.clone()),
                Cell::opt_num(serving.serving_quantity),
                Cell::opt_str(serving.note.clone()),
            ]);
        }
        for (step, text) in recipe.instructions.iter().enumerate() {
            steps.push(vec![
                Cell::Str(id.clone()),
                Cell::from(step + 1),
                match text {
                    Value::String(s) => Cell::Str(s.clone()),
                    other => Cell::Str(other.to_string()),
                },
            ]);
        }
    }
    (meta.finish(), ingredients.finish(), steps.finish())
}

/// Compares our per-entry arithmetic against YAZIO's own daily totals.
///
/// This is the cheapest possible check that the whole export is right: if a
/// product is scaled wrongly, a recipe is misread, or a fetch quietly failed,
/// the day it happened on stops adding up.
pub(super) fn reconcile(
    daily: &[&DailyNutrients],
    entries: &[NutritionRow],
    warnings: &mut Warnings,
) {
    let energy = index_of("energy.energy").expect("energy is a known nutrient");
    let computed = totals_by(entries, |row| row.date.as_str());
    let mut off = 0;
    for day in daily {
        let ours = computed
            .get(day.date.as_str())
            .and_then(|(_, n)| n.get(energy))
            .unwrap_or(0.0);
        let residual = day.energy - ours;
        let tolerance = (day.energy.abs() * 0.005).max(1.0);
        if residual.abs() > tolerance {
            off += 1;
            if off <= 10 {
                warnings.note(
                    "Reconcile",
                    &day.date,
                    format!(
                        "computed {ours:.1} kcal against YAZIO's {:.1} ({residual:+.1})",
                        day.energy
                    ),
                );
            }
        }
    }
    if off > 10 {
        warnings.note(
            "Reconcile",
            "",
            format!("{off} day(s) disagree with YAZIO's totals; the first 10 are listed"),
        );
    }
}

/// Sums the per-entry nutrients of every row sharing a key.
fn totals_by<'a, K: Ord>(
    entries: &'a [NutritionRow],
    key: impl Fn(&'a NutritionRow) -> K,
) -> BTreeMap<K, (usize, NutrientVec)> {
    let mut totals: BTreeMap<K, (usize, NutrientVec)> = BTreeMap::new();
    for row in entries {
        let slot = totals.entry(key(row)).or_default();
        slot.0 += 1;
        slot.1.add_scaled(&row.nutrients, 1.0);
    }
    totals
}

pub(super) fn daily_rows(
    dates: &[String],
    daily: &[DailyNutrients],
    entries: &[NutritionRow],
    exercises: &HashMap<String, Exercises>,
    summary: &HashMap<String, ExerciseSummary>,
    water: &HashMap<String, Water>,
) -> Table {
    let computed = totals_by(entries, |row| row.date.as_str());
    let totals: HashMap<&str, &DailyNutrients> =
        daily.iter().map(|d| (d.date.as_str(), d)).collect();
    // the four macros stay as YAZIO reports them — those totals are
    // authoritative — so only the remaining nutrients are computed here
    let mut builder = NutrientTableBuilder::new(
        "daily_summary",
        [
            "date",
            "energy_kcal",
            "energy_goal_kcal",
            "carbs_g",
            "protein_g",
            "fat_g",
            "steps",
            "activity_energy_kcal",
            "water_ml",
        ],
        &[
            "energy.energy",
            "nutrient.carb",
            "nutrient.protein",
            "nutrient.fat",
        ],
    );
    for date in dates {
        let day = totals.get(date.as_str());
        // null, not zero, where the day was never fetched or nothing was logged
        let activity = exercises.get(date).and_then(|e| e.activity.as_ref());
        let range = summary.get(date);
        builder.push(
            vec![
                Cell::Str(date.clone()),
                Cell::opt_num(day.map(|d| d.energy)),
                Cell::opt_num(day.map(|d| d.energy_goal)),
                Cell::opt_num(day.map(|d| d.carb)),
                Cell::opt_num(day.map(|d| d.protein)),
                Cell::opt_num(day.map(|d| d.fat)),
                Cell::opt_num(range.map(|r| r.steps).or(activity.map(|a| a.steps))),
                Cell::opt_num(range.map(|r| r.energy).or(activity.map(|a| a.energy))),
                Cell::opt_num(water.get(date).map(|w| w.water_intake)),
            ],
            computed
                .get(date.as_str())
                .map(|(_, n)| n.clone())
                .unwrap_or_default(),
        );
    }
    builder.finish()
}

pub(super) fn meal_rows(entries: &[NutritionRow]) -> Table {
    let mut builder =
        NutrientTableBuilder::new("meal_summary", ["date", "meal", "entry_count"], &[]);
    for ((date, meal), (count, nutrients)) in
        totals_by(entries, |row| (row.date.as_str(), row.meal.as_str()))
    {
        builder.push(
            vec![
                Cell::Str(date.to_owned()),
                Cell::Str(meal.to_owned()),
                Cell::from(count),
            ],
            nutrients,
        );
    }
    builder.finish()
}

#[cfg(test)]
#[path = "../tests/export/diary.rs"]
mod tests;
