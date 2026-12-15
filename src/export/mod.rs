pub mod dataset;
mod diary;
pub mod fetch;
pub mod nutrient;
pub mod tables;

use crate::api::Client;
use crate::error::{Error, Result};
use crate::format::{Format, Layout};
use crate::model::{
    BodyValue, DietaryPreferences, ExerciseSummary, FastingSession, Settings, StreakDay,
    Subscription, User,
};
use crate::table::{Cell, Table, TableBuilder};
use dataset::Dataset;
use diary::{daily_rows, meal_rows, nutrition_entries, nutrition_table, recipe_tables, reconcile};
use fetch::{Warnings, tables_table};
use futures_util::stream::{self, StreamExt};
use std::collections::{BTreeSet, HashMap, HashSet};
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
