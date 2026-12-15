use crate::api::Client;
use crate::dataset::{self, Dataset};
use crate::error::{Error, Result};
use crate::fetch::{Warnings, tables_table};
use crate::format::{Format, Layout};
use crate::model::{
    BodyValue, ConsumedItems, ConsumedProduct, DailyNutrients, DietaryPreferences, ExerciseSummary,
    Exercises, FastingSession, Product, Recipe, RecipePortion, Settings, SimpleProduct, StreakDay,
    Subscription, User, Water,
};
use crate::nutrient::{NutrientTableBuilder, NutrientVec};
use crate::table::{Cell, Table, TableBuilder};
use crate::tables;
use futures_util::stream::{self, StreamExt};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::future::Future;
use std::io::{BufWriter, Write};
use std::path::Path;
use time::macros::format_description;
use time::{Date, OffsetDateTime};

#[derive(Clone)]
pub struct ExportOptions {
    pub from: Option<String>,
    pub to: Option<String>,
    pub datasets: BTreeSet<Dataset>,
    /// Fetch per-day detail for every date in the range rather than only for
    /// days the range endpoints report. Thorough, but far more requests.
    pub all_days: bool,
    /// Blank the profile fields that identify the account.
    pub redact: bool,
    pub concurrency: usize,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            datasets: dataset::ALL.into_iter().collect(),
            all_days: false,
            redact: false,
            concurrency: 8,
        }
    }
}

impl ExportOptions {
    fn wants(&self, dataset: Dataset) -> bool {
        self.datasets.contains(&dataset)
    }
}

pub struct Progress {
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
}

pub struct Report {
    pub tables: Vec<Table>,
    pub stats: Stats,
}

impl Report {
    pub fn table(&self, name: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.name == name)
    }

    pub fn write_to_dir(&self, dir: &Path, formats: &[Format], layout: Layout) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        for &format in formats {
            let (per_table, bundle) = format.resolve(layout);
            if per_table {
                for table in &self.tables {
                    let path = dir.join(format!("{}.{}", table.name, format.extension()));
                    let mut writer = BufWriter::new(File::create(path)?);
                    format.write_table(&mut writer, table)?;
                    writer.flush()?;
                }
            }
            if bundle {
                let path = dir.join(format!("export.{}", format.extension()));
                let mut writer = BufWriter::new(File::create(path)?);
                format.write_bundle(&mut writer, &self.tables)?;
                writer.flush()?;
            }
        }
        Ok(())
    }
}

pub async fn export(
    client: &Client,
    opts: &ExportOptions,
    mut progress: impl FnMut(Progress),
) -> Result<Report> {
    let to = match &opts.to {
        Some(date) => check_date(date)?,
        None => today(),
    };
    let from = match &opts.from {
        Some(date) => check_date(date)?,
        None => registration_date(client).await?,
    };
    if from > to {
        return Err(Error::DateRange { from, to });
    }

    progress(Progress {
        phase: "Daily totals",
        done: 0,
        total: 1,
    });
    let mut warnings = Warnings::default();
    let mut daily = if [
        Dataset::Diary,
        Dataset::Goals,
        Dataset::Feelings,
        Dataset::Water,
        Dataset::Activity,
    ]
    .into_iter()
    .any(|dataset| opts.wants(dataset))
    {
        client.daily_nutrients(&from, &to).await?
    } else {
        Vec::new()
    };
    daily.sort_by(|a, b| a.date.cmp(&b.date));

    // Every day in the requested range gets a row, so a day with steps but no
    // food no longer vanishes. Per-day *requests* are a different matter: the
    // range is often years long, so by default only days the range endpoints
    // report as having data are fetched in detail.
    let dates_all = date_range(&from, &to)?;
    let dates: Vec<String> = if opts.all_days {
        dates_all.clone()
    } else {
        daily.iter().map(|d| d.date.clone()).collect()
    };
    let workers = opts.concurrency;

    // The diary is by far the most expensive thing here - one request per
    // logged day, plus one per distinct product and recipe - so a selection
    // that does not include it must not pay for it. `--include weight` used to
    // issue thousands of requests to produce one table.
    let consumed = if opts.wants(Dataset::Diary) {
        fetch_map(
            &dates,
            workers,
            "Food logs",
            &mut progress,
            &mut warnings,
            |date| async move { (date.clone(), client.consumed(&date).await) },
        )
        .await
    } else {
        HashMap::new()
    };

    // Products and recipes exist to name and quantify diary entries, so they
    // are only worth fetching when the diary itself is. `Dataset::requires`
    // already pulls Diary back in when either is asked for.
    let product_ids: Vec<String> = if opts.wants(Dataset::Products) {
        consumed
            .values()
            .flat_map(|items| items.products.iter().map(|p| p.product_id.clone()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let products = fetch_map(
        &product_ids,
        workers,
        "Products",
        &mut progress,
        &mut warnings,
        |id| async move { (id.clone(), client.product(&id).await) },
    )
    .await;

    let recipe_ids: Vec<String> = if opts.wants(Dataset::Recipes) {
        consumed
            .values()
            .flat_map(|items| items.recipe_portions.iter().map(|r| r.recipe_id.clone()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    let recipes = fetch_map(
        &recipe_ids,
        workers,
        "Recipes",
        &mut progress,
        &mut warnings,
        |id| async move { (id.clone(), client.recipe(&id).await) },
    )
    .await;

    progress(Progress {
        phase: "Account",
        done: 0,
        total: 1,
    });
    let account = fetch_account(client, opts, &from, &to, &mut warnings).await;

    let exercises = if opts.wants(Dataset::Activity) {
        let activity_dates: Vec<_> = dates_all
            .iter()
            .filter(|date| {
                account.exercise_summary.contains_key(*date) || dates.binary_search(date).is_ok()
            })
            .cloned()
            .collect();
        fetch_map(
            &activity_dates,
            workers,
            "Activity",
            &mut progress,
            &mut warnings,
            |date| async move { (date.clone(), client.exercises(&date).await) },
        )
        .await
    } else {
        HashMap::new()
    };

    let water = if opts.wants(Dataset::Water) {
        fetch_map(
            &dates,
            workers,
            "Water",
            &mut progress,
            &mut warnings,
            |date| async move { (date.clone(), client.water(&date).await) },
        )
        .await
    } else {
        HashMap::new()
    };

    let goals = if opts.wants(Dataset::Goals) {
        fetch_map(
            &dates,
            workers,
            "Goals",
            &mut progress,
            &mut warnings,
            |date| async move {
                let pair = async {
                    Ok((
                        client.goals(&date).await?,
                        client.goals_unmodified(&date).await?,
                    ))
                }
                .await;
                (date.clone(), pair)
            },
        )
        .await
    } else {
        HashMap::new()
    };

    let feelings = if opts.wants(Dataset::Feelings) {
        fetch_map(
            &dates,
            workers,
            "Feelings",
            &mut progress,
            &mut warnings,
            |date| async move { (date.clone(), client.feeling(&date).await) },
        )
        .await
    } else {
        HashMap::new()
    };

    progress(Progress {
        phase: "Writing files",
        done: 0,
        total: 1,
    });
    let entries = nutrition_entries(&dates, &consumed, &products, &recipes, &mut warnings);
    // Without the diary there is nothing to reconcile against, and comparing
    // YAZIO's totals to an empty entry list would flag every single day.
    if opts.wants(Dataset::Diary) {
        let complete: Vec<_> = daily
            .iter()
            .filter(|day| {
                consumed.get(&day.date).is_some_and(|items| {
                    items
                        .products
                        .iter()
                        .all(|p| products.contains_key(&p.product_id))
                        && items
                            .recipe_portions
                            .iter()
                            .all(|r| recipes.contains_key(&r.recipe_id))
                })
            })
            .collect();
        reconcile(&complete, &entries, &mut warnings);
    }
    let summary = daily_rows(
        &dates_all,
        &daily,
        &entries,
        &exercises,
        &account.exercise_summary,
        &water,
    );
    let meals = meal_rows(&entries);
    let (recipe_meta, recipe_ingredients, recipe_instructions) = recipe_tables(&recipes);

    let stats = Stats {
        days: daily.len(),
        entries: entries.len(),
        products: products.len(),
        recipes: recipes.len(),
        warnings: warnings.len(),
        failures: warnings.failures(),
    };

    let (product_meta, product_servings) = tables::products(&products);
    let (daily_activity, workouts) =
        tables::activity(&dates_all, &account.exercise_summary, &exercises);
    let (fasting_history, fasting_periods, fasting_patches) = tables::fasting(&account.fasting);

    let mut tables = vec![
        nutrition_table(&entries),
        summary,
        meals,
        tables::goals(&dates_all, &goals),
        daily_activity,
        workouts,
        tables::weight(&account.weight),
        tables::body_values(&[]),
        tables::feelings(&dates_all, &feelings),
        tables::streak(&dates_all, &account.streak),
        product_meta,
        product_servings,
        recipe_meta,
        recipe_ingredients,
        recipe_instructions,
        tables::settings(&account.settings, &account.preferences),
        tables::subscriptions(&account.subscriptions),
        fasting_history,
        fasting_periods,
        fasting_patches,
    ];
    if let Some(user) = &account.user {
        tables.push(tables::profile(user, opts.redact));
    }

    // the index goes first so a reader meets the schema before the data, and
    // it is built before the meta/warnings tables are appended to itself
    let index = tables_table(&tables);
    tables.insert(0, meta_table(client.version(), &from, &to, &stats));
    tables.insert(1, index);
    tables.push(warnings.into_table());

    Ok(Report { tables, stats })
}

/// Whole-account and whole-range responses, gathered concurrently.
#[derive(Default)]
struct Account {
    user: Option<User>,
    settings: Settings,
    preferences: DietaryPreferences,
    subscriptions: Vec<Subscription>,
    streak: HashMap<String, StreakDay>,
    fasting: Vec<FastingSession>,
    exercise_summary: HashMap<String, ExerciseSummary>,
    weight: Vec<BodyValue>,
}

/// Runs a request, recording a failure and yielding the fallback rather than
/// aborting the whole export for one endpoint.
async fn optional<T>(
    task: impl Future<Output = Result<T>>,
    phase: &'static str,
    key: &str,
    warnings: &mut Warnings,
    fallback: T,
) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => {
            warnings.record(phase, key, &error);
            fallback
        }
    }
}

async fn fetch_account(
    client: &Client,
    opts: &ExportOptions,
    from: &str,
    to: &str,
    warnings: &mut Warnings,
) -> Account {
    // Everything below costs one request regardless of range length.
    let mut account = Account::default();

    if opts.wants(Dataset::Account) {
        account.user = match client.user().await {
            Ok(user) => Some(user),
            Err(error) => {
                warnings.record("Account", "user", &error);
                None
            }
        };
        account.settings = optional(
            client.settings(),
            "Account",
            "settings",
            warnings,
            Settings::default(),
        )
        .await;
        account.preferences = optional(
            client.dietary_preferences(),
            "Account",
            "dietary-preferences",
            warnings,
            DietaryPreferences::default(),
        )
        .await;
        account.subscriptions = optional(
            client.subscriptions(),
            "Account",
            "subscription",
            warnings,
            Vec::new(),
        )
        .await;
    }

    if opts.wants(Dataset::Streak) {
        account.streak = optional(
            client.streak(),
            "Account",
            "streak",
            warnings,
            HashMap::new(),
        )
        .await;
    }

    if opts.wants(Dataset::Fasting) {
        account.fasting = optional(
            client.fasting_history(),
            "Account",
            "fasting-countdowns/history",
            warnings,
            Vec::new(),
        )
        .await;
    }

    if opts.wants(Dataset::Activity) {
        let summary = optional(
            client.exercise_summary(from, to),
            "Account",
            "exercises/summary-daily",
            warnings,
            Vec::new(),
        )
        .await;
        account.exercise_summary = summary.into_iter().map(|s| (s.date.clone(), s)).collect();
    }

    if opts.wants(Dataset::Weight) {
        account.weight = optional(
            client.body_values("weight", from, to),
            "Account",
            "bodyvalues/weight",
            warnings,
            Vec::new(),
        )
        .await;
        account.weight.sort_by(|a, b| a.date.cmp(&b.date));
    }

    account
}

async fn registration_date(client: &Client) -> Result<String> {
    let user = client.user().await?;
    Ok(user
        .registration_date
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_owned())
}

async fn fetch_map<T, Fut>(
    keys: &[String],
    concurrency: usize,
    phase: &'static str,
    progress: &mut impl FnMut(Progress),
    warnings: &mut Warnings,
    request: impl Fn(String) -> Fut,
) -> HashMap<String, T>
where
    Fut: Future<Output = (String, Result<T>)>,
{
    let total = keys.len();
    progress(Progress {
        phase,
        done: 0,
        total,
    });
    let mut stream = stream::iter(keys.iter().cloned())
        .map(&request)
        .buffer_unordered(concurrency.max(1));

    let mut out = HashMap::new();
    let mut done = 0;
    while let Some((key, result)) = stream.next().await {
        done += 1;
        progress(Progress { phase, done, total });
        match result {
            Ok(value) => {
                out.insert(key, value);
            }
            Err(error) => warnings.record(phase, &key, &error),
        }
    }
    out
}

fn meta_table(version: &str, from: &str, to: &str, stats: &Stats) -> Table {
    let mut builder = TableBuilder::new(
        "meta",
        [
            "tool_version",
            "api_version",
            "from",
            "to",
            "generated_at",
            "days",
            "entries",
            "products",
            "warnings",
        ],
    );
    builder.push(vec![
        Cell::Str(env!("CARGO_PKG_VERSION").to_owned()),
        Cell::Str(version.to_owned()),
        Cell::Str(from.to_owned()),
        Cell::Str(to.to_owned()),
        Cell::Str(now()),
        Cell::from(stats.days),
        Cell::from(stats.entries),
        Cell::from(stats.products),
        Cell::from(stats.warnings),
    ]);
    builder.finish()
}

/// Counts summarising a run, for the `meta` table and the closing CLI line.
#[derive(Default, Clone, Copy)]
pub struct Stats {
    pub days: usize,
    pub entries: usize,
    pub products: usize,
    pub recipes: usize,
    /// Every warning, including observations about the data.
    pub warnings: usize,
    /// Only the warnings that represent a request that did not succeed.
    ///
    /// What `--strict` should key on: a reconciliation note is expected on a
    /// healthy account and is not something a caller can act on.
    pub failures: usize,
}

/// An intermediate per-entry row. Kept as a struct rather than built straight
/// into a [`Table`] because `daily_summary` and `meal_summary` aggregate over
/// it.
struct NutritionRow {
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

fn nutrition_table(entries: &[NutritionRow]) -> Table {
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

fn nutrition_entries(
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

fn recipe_tables(recipes: &HashMap<String, Recipe>) -> (Table, Table, Table) {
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
                    serde_json::Value::String(s) => Cell::Str(s.clone()),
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
fn reconcile(daily: &[&DailyNutrients], entries: &[NutritionRow], warnings: &mut Warnings) {
    let energy = crate::nutrient::index_of("energy.energy").expect("energy is a known nutrient");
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

fn daily_rows(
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

fn meal_rows(entries: &[NutritionRow]) -> Table {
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

const DATE: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

fn today() -> String {
    local_now()
        .date()
        .format(DATE)
        .expect("date formatting is infallible")
}

fn local_now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}

const TIMESTAMP: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day] [hour]:[minute]:[second]");

fn now() -> String {
    local_now()
        .format(TIMESTAMP)
        .expect("timestamp formatting is infallible")
}

fn check_date(date: &str) -> Result<String> {
    Date::parse(date, DATE).map_err(|_| Error::Date(date.to_owned()))?;
    Ok(date.to_owned())
}

/// Every date from `from` to `to`, inclusive.
fn date_range(from: &str, to: &str) -> Result<Vec<String>> {
    let start = Date::parse(from, DATE).map_err(|_| Error::Date(from.to_owned()))?;
    let end = Date::parse(to, DATE).map_err(|_| Error::Date(to.to_owned()))?;
    let mut dates = Vec::new();
    let mut date = start;
    while date <= end {
        dates.push(date.format(DATE).expect("date formatting is infallible"));
        if date == end {
            break;
        }
        date = date.next_day().expect("date range stays in bounds");
    }
    Ok(dates)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            nutrients: NutrientVec::from_map(
                &crate::model::Nutrients::from_pairs(&[("energy.energy", energy)]),
                1.0,
            ),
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
            &crate::model::Nutrients::from_pairs(&[
                ("energy.energy", 10.0),
                ("nutrient.dietaryfiber", 2.0),
            ]),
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
}
