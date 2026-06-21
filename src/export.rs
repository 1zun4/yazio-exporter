use crate::api::Client;
use crate::error::{Error, Result};
use crate::model::{
    ConsumedItems, ConsumedProduct, DailyNutrients, Exercises, Nutrients, Product, RecipePortion,
    SimpleProduct, Water,
};
use clap::ValueEnum;
use futures::stream::{self, StreamExt};
use serde::{Serialize, Serializer};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::Path;
use time::macros::format_description;
use time::{Date, OffsetDateTime};

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    Csv,
    Json,
    Toon,
}

impl Format {
    fn extension(self) -> &'static str {
        match self {
            Format::Csv => "csv",
            Format::Json => "json",
            Format::Toon => "toon",
        }
    }

    fn encode<T: Serialize>(self, rows: &[T]) -> Result<String> {
        match self {
            Format::Csv => to_csv(rows),
            Format::Json => Ok(serde_json::to_string_pretty(rows)?),
            Format::Toon => Ok(serde_toon2::to_string(&rows)?),
        }
    }
}

#[derive(Clone)]
pub struct ExportOptions {
    pub from: Option<String>,
    pub to: Option<String>,
    pub formats: Vec<Format>,
    pub activity: bool,
    pub water: bool,
    pub concurrency: usize,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            formats: vec![Format::Csv],
            activity: true,
            water: true,
            concurrency: 8,
        }
    }
}

pub struct Progress {
    pub phase: &'static str,
    pub done: usize,
    pub total: usize,
}

pub struct OutputFile {
    pub name: String,
    pub content: String,
}

pub struct Report {
    pub files: Vec<OutputFile>,
    pub days: usize,
    pub entries: usize,
    pub products: usize,
}

impl Report {
    pub fn write_to_dir(&self, dir: &Path) -> Result<()> {
        std::fs::create_dir_all(dir)?;
        for file in &self.files {
            std::fs::write(dir.join(&file.name), &file.content)?;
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
    let mut daily = client.daily_nutrients(&from, &to).await?;
    daily.sort_by(|a, b| a.date.cmp(&b.date));
    let dates: Vec<String> = daily.iter().map(|d| d.date.clone()).collect();
    let workers = opts.concurrency;

    let consumed = fetch_map(
        &dates,
        workers,
        "Food logs",
        &mut progress,
        |date| async move { (date.clone(), client.consumed(&date).await) },
    )
    .await;

    let product_ids: Vec<String> = consumed
        .values()
        .flat_map(|items| items.products.iter().map(|p| p.product_id.clone()))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let products = fetch_map(
        &product_ids,
        workers,
        "Products",
        &mut progress,
        |id| async move { (id.clone(), client.product(&id).await) },
    )
    .await;

    let exercises = if opts.activity {
        fetch_map(
            &dates,
            workers,
            "Activity",
            &mut progress,
            |date| async move { (date.clone(), client.exercises(&date).await) },
        )
        .await
    } else {
        HashMap::new()
    };

    let water = if opts.water {
        fetch_map(&dates, workers, "Water", &mut progress, |date| async move {
            (date.clone(), client.water(&date).await)
        })
        .await
    } else {
        HashMap::new()
    };

    progress(Progress {
        phase: "Writing files",
        done: 0,
        total: 1,
    });
    let entries = nutrition_entries(&daily, &consumed, &products);
    let summary = daily_rows(&daily, &exercises, &water);
    let meals = meal_rows(&entries);

    let mut files = Vec::new();
    for &format in &opts.formats {
        render(format, "nutrition_log", &entries, &mut files)?;
        render(format, "daily_summary", &summary, &mut files)?;
        render(format, "meal_summary", &meals, &mut files)?;
    }

    Ok(Report {
        days: daily.len(),
        entries: entries.len(),
        products: products.len(),
        files,
    })
}

fn render<T: Serialize>(
    format: Format,
    name: &str,
    rows: &[T],
    files: &mut Vec<OutputFile>,
) -> Result<()> {
    files.push(OutputFile {
        name: format!("{name}.{}", format.extension()),
        content: format.encode(rows)?,
    });
    Ok(())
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
        if let Ok(value) = result {
            out.insert(key, value);
        }
    }
    out
}

#[derive(Serialize)]
struct NutritionRow {
    date: String,
    time: String,
    meal: String,
    product: String,
    producer: String,
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(serialize_with = "number")]
    amount: f64,
    serving: String,
    #[serde(serialize_with = "number_opt")]
    serving_quantity: Option<f64>,
    #[serde(serialize_with = "number")]
    energy_kcal: f64,
    #[serde(serialize_with = "number")]
    protein_g: f64,
    #[serde(serialize_with = "number")]
    fat_g: f64,
    #[serde(serialize_with = "number")]
    carbs_g: f64,
}

#[derive(Serialize)]
struct DailyRow {
    date: String,
    #[serde(serialize_with = "number")]
    energy_kcal: f64,
    #[serde(serialize_with = "number")]
    energy_goal_kcal: f64,
    #[serde(serialize_with = "number")]
    carbs_g: f64,
    #[serde(serialize_with = "number")]
    protein_g: f64,
    #[serde(serialize_with = "number")]
    fat_g: f64,
    #[serde(serialize_with = "number")]
    steps: f64,
    #[serde(serialize_with = "number")]
    activity_energy_kcal: f64,
    #[serde(serialize_with = "number")]
    water_ml: f64,
}

#[derive(Serialize)]
struct MealRow {
    date: String,
    meal: String,
    #[serde(serialize_with = "number")]
    energy_kcal: f64,
}

fn nutrition_entries(
    daily: &[DailyNutrients],
    consumed: &HashMap<String, ConsumedItems>,
    products: &HashMap<String, Product>,
) -> Vec<NutritionRow> {
    let mut rows = Vec::new();
    for day in daily {
        let Some(items) = consumed.get(&day.date) else {
            continue;
        };
        for entry in &items.products {
            rows.push(product_row(
                &day.date,
                entry,
                products.get(&entry.product_id),
            ));
        }
        for entry in &items.simple_products {
            rows.push(simple_row(&day.date, entry));
        }
        for entry in &items.recipe_portions {
            rows.push(recipe_row(&day.date, entry));
        }
    }
    rows
}

fn product_row(date: &str, entry: &ConsumedProduct, product: Option<&Product>) -> NutritionRow {
    let nutrients = product.map(|p| &p.nutrients);
    let total = |of: fn(&Nutrients) -> f64| entry.amount * nutrients.map_or(0.0, of);
    NutritionRow {
        date: date.to_owned(),
        time: entry.date.clone(),
        meal: entry.daytime.clone(),
        product: product
            .and_then(|p| p.name.clone())
            .unwrap_or_else(|| format!("Unknown ({})", entry.product_id)),
        producer: product.and_then(|p| p.producer.clone()).unwrap_or_default(),
        kind: "product",
        amount: entry.amount,
        serving: entry.serving.clone().unwrap_or_default(),
        serving_quantity: entry.serving_quantity,
        energy_kcal: total(Nutrients::energy),
        protein_g: total(Nutrients::protein),
        fat_g: total(Nutrients::fat),
        carbs_g: total(Nutrients::carbs),
    }
}

fn simple_row(date: &str, entry: &SimpleProduct) -> NutritionRow {
    NutritionRow {
        date: date.to_owned(),
        time: entry.date.clone(),
        meal: entry.daytime.clone(),
        product: entry
            .name
            .clone()
            .unwrap_or_else(|| "Quick added".to_owned()),
        producer: String::new(),
        kind: "simple_product",
        amount: 0.0,
        serving: String::new(),
        serving_quantity: None,
        energy_kcal: entry.nutrients.energy(),
        protein_g: entry.nutrients.protein(),
        fat_g: entry.nutrients.fat(),
        carbs_g: entry.nutrients.carbs(),
    }
}

// recipe macros stay in the daily totals; not broken out per entry
fn recipe_row(date: &str, entry: &RecipePortion) -> NutritionRow {
    NutritionRow {
        date: date.to_owned(),
        time: entry.date.clone(),
        meal: entry.daytime.clone(),
        product: format!("Recipe ({})", entry.recipe_id),
        producer: String::new(),
        kind: "recipe_portion",
        amount: entry.portion_count,
        serving: "portion".to_owned(),
        serving_quantity: Some(entry.portion_count),
        energy_kcal: 0.0,
        protein_g: 0.0,
        fat_g: 0.0,
        carbs_g: 0.0,
    }
}

fn daily_rows(
    daily: &[DailyNutrients],
    exercises: &HashMap<String, Exercises>,
    water: &HashMap<String, Water>,
) -> Vec<DailyRow> {
    daily
        .iter()
        .map(|day| {
            let activity = exercises.get(&day.date).and_then(|e| e.activity);
            DailyRow {
                date: day.date.clone(),
                energy_kcal: day.energy,
                energy_goal_kcal: day.energy_goal,
                carbs_g: day.carb,
                protein_g: day.protein,
                fat_g: day.fat,
                steps: activity.map_or(0.0, |a| a.steps),
                activity_energy_kcal: activity.map_or(0.0, |a| a.energy),
                water_ml: water.get(&day.date).map_or(0.0, |w| w.water_intake),
            }
        })
        .collect()
}

fn meal_rows(entries: &[NutritionRow]) -> Vec<MealRow> {
    let mut totals: BTreeMap<(&str, &str), f64> = BTreeMap::new();
    for row in entries {
        *totals.entry((&row.date, &row.meal)).or_default() += row.energy_kcal;
    }
    totals
        .into_iter()
        .map(|((date, meal), energy_kcal)| MealRow {
            date: date.to_owned(),
            meal: meal.to_owned(),
            energy_kcal,
        })
        .collect()
}

fn to_csv<T: Serialize>(rows: &[T]) -> Result<String> {
    let mut writer = csv::WriterBuilder::new()
        .terminator(csv::Terminator::Any(b'\n'))
        .from_writer(Vec::new());
    for row in rows {
        writer.serialize(row)?;
    }
    let bytes = writer.into_inner().map_err(|e| e.into_error())?;
    Ok(String::from_utf8(bytes).expect("csv output is valid utf-8"))
}

// round to two decimals, then emit whole numbers as integers so no format shows a stray ".0"
fn number<S: Serializer>(value: &f64, serializer: S) -> std::result::Result<S::Ok, S::Error> {
    let rounded = (value * 100.0).round() / 100.0;
    if rounded.fract() == 0.0 && rounded.abs() < i64::MAX as f64 {
        serializer.serialize_i64(rounded as i64)
    } else {
        serializer.serialize_f64(rounded)
    }
}

fn number_opt<S: Serializer>(
    value: &Option<f64>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    match value {
        Some(value) => number(value, serializer),
        None => serializer.serialize_none(),
    }
}

const DATE: &[time::format_description::FormatItem<'static>] =
    format_description!("[year]-[month]-[day]");

fn today() -> String {
    OffsetDateTime::now_local()
        .unwrap_or_else(|_| OffsetDateTime::now_utc())
        .date()
        .format(DATE)
        .expect("date formatting is infallible")
}

fn check_date(date: &str) -> Result<String> {
    Date::parse(date, DATE).map_err(|_| Error::Date(date.to_owned()))?;
    Ok(date.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(date: &str, meal: &str, energy: f64) -> NutritionRow {
        NutritionRow {
            date: date.into(),
            time: String::new(),
            meal: meal.into(),
            product: String::new(),
            producer: String::new(),
            kind: "product",
            amount: 0.0,
            serving: String::new(),
            serving_quantity: None,
            energy_kcal: energy,
            protein_g: 0.0,
            fat_g: 0.0,
            carbs_g: 0.0,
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
            Format::Csv.encode(&meal_rows(&entries)).unwrap(),
            "date,meal,energy_kcal\n2026-05-01,dinner,200\n2026-05-01,lunch,150\n"
        );
    }

    #[test]
    fn each_format_encodes_rows() {
        let meals = meal_rows(&[entry("2026-05-01", "dinner", 200.0)]);
        for format in [Format::Csv, Format::Json, Format::Toon] {
            let out = format.encode(&meals).unwrap();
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
}
