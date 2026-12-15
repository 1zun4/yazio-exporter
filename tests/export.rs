//! End-to-end tests against a stub API.
//!
//! These cover the behaviours that are easy to break and hard to notice: a
//! missing record is not a failure, a failing one is recorded rather than
//! swallowed, and every table still encodes to TOON's compact tabular form.

use serde_json::json;
use std::collections::BTreeSet;
use std::time::Duration;
use tokio::join;
use wiremock::matchers::{body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};
use yazio_exporter::{Cell, Error};
use yazio_exporter::{Client, Dataset, ExportOptions, Format, Layout, Report, dataset, export};

const DATE: &str = "2026-05-01";

async fn stub() -> MockServer {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/v9/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "token", "refresh_token": "refresh"
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v9/user/consumed-items/nutrients-daily"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "date": DATE, "energy": 250.0, "carb": 10.0, "protein": 5.0, "fat": 2.0,
                "energy_goal": 2000.0
            }])),
        )
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v9/user/consumed-items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "products": [{
                "id": "entry-1", "product_id": "prod-1", "date": "2026-05-01 12:00:00",
                "daytime": "lunch", "amount": 100.0, "serving": "portion",
                "serving_quantity": 1.0
            }],
            "recipe_portions": [],
            "simple_products": []
        })))
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/v9/products/prod-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "Oats", "producer": "Acme", "base_unit": "g", "category": "cereals",
            "is_verified": true,
            "servings": [{ "serving": "portion", "amount": 100.0 }],
            // per one base unit, as YAZIO reports them
            "nutrients": {
                "energy.energy": 2.5, "nutrient.carb": 0.1, "nutrient.protein": 0.05,
                "nutrient.fat": 0.02, "mineral.iron": 0.000034
            }
        })))
        .mount(&server)
        .await;

    server
}

fn diary_only() -> BTreeSet<Dataset> {
    dataset::resolve(&[Dataset::Diary, Dataset::Products], &[]).0
}

async fn run(server: &MockServer, datasets: BTreeSet<Dataset>) -> Report {
    let client = Client::with_base(server.uri());
    client.login("user@example.com", "secret").await.unwrap();
    export(
        &client,
        &ExportOptions {
            from: Some(DATE.into()),
            to: Some(DATE.into()),
            datasets,
            ..Default::default()
        },
        |_| {},
    )
    .await
    .unwrap()
}

fn table<'a>(report: &'a Report, name: &str) -> &'a yazio_exporter::Table {
    report.table(name).expect("table is always emitted")
}

#[tokio::test]
async fn exports_the_diary_with_nutrients_scaled_by_amount() {
    let server = stub().await;
    let report = run(&server, diary_only()).await;

    let log = table(&report, "nutrition_log");
    assert_eq!(log.rows.len(), 1);
    let at = |name: &str| log.columns.iter().position(|c| c == name).unwrap();
    // 100 g x 2.5 kcal per gram
    assert_eq!(
        log.rows[0][at("energy_kcal")],
        yazio_exporter::Cell::Int(250)
    );
    assert_eq!(
        log.rows[0][at("product")],
        yazio_exporter::Cell::Str("Oats".into())
    );
    // 0.000034 g/g x 100 g = 3.4 mg
    assert_eq!(log.rows[0][at("iron_mg")], yazio_exporter::Cell::Num(3.4));

    // matches YAZIO's own total, so nothing is flagged
    assert!(table(&report, "warnings").is_empty());
}

#[tokio::test]
async fn a_missing_record_is_not_a_failure_but_a_broken_request_is() {
    let server = stub().await;
    // no water logged that day
    Mock::given(method("GET"))
        .and(path("/v9/user/water-intake"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    // ...but the exercise endpoint is genuinely broken
    Mock::given(method("GET"))
        .and(path("/v9/user/exercises"))
        .and(query_param("date", DATE))
        .respond_with(ResponseTemplate::new(500))
        .mount(&server)
        .await;

    let datasets = dataset::resolve(&[Dataset::Diary, Dataset::Water, Dataset::Activity], &[]).0;
    let report = run(&server, datasets).await;

    let warnings = table(&report, "warnings");
    let messages: Vec<_> = warnings
        .rows
        .iter()
        .map(|row| format!("{:?}", row[1]))
        .collect();
    assert!(
        messages.iter().any(|m| m.contains("exercises")),
        "the 500 should be recorded: {messages:?}"
    );
    assert!(
        !messages.iter().any(|m| m.contains("water")),
        "a 404 means nothing was logged, not that anything failed: {messages:?}"
    );
    assert_eq!(report.stats.warnings, warnings.rows.len());
}

#[tokio::test]
async fn reconciliation_flags_a_day_that_stops_adding_up() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v9/oauth/token"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(serde_json::json!({ "access_token": "token" })),
        )
        .mount(&server)
        .await;
    // YAZIO says 900 kcal...
    Mock::given(method("GET"))
        .and(path("/v9/user/consumed-items/nutrients-daily"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(serde_json::json!([{
                "date": DATE, "energy": 900.0, "energy_goal": 2000.0
            }])),
        )
        .mount(&server)
        .await;
    // ...but the day's entries are empty
    Mock::given(method("GET"))
        .and(path("/v9/user/consumed-items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "products": [], "recipe_portions": [], "simple_products": []
        })))
        .mount(&server)
        .await;

    let report = run(&server, diary_only()).await;
    let warnings = table(&report, "warnings");
    assert_eq!(warnings.rows.len(), 1, "{:?}", warnings.rows);
    assert_eq!(report.stats.failures, 0);
    assert_eq!(
        warnings.rows[0][0],
        yazio_exporter::Cell::Str("Reconcile".into())
    );
}

#[tokio::test]
async fn every_table_encodes_to_toon_tabular_form_in_both_layouts() {
    let server = stub().await;
    let report = run(&server, diary_only()).await;

    for table in &report.tables {
        assert!(
            table.has_valid_columns(),
            "{} has a dotted column, which a TOON decoder would re-nest",
            table.name
        );
        let toon = Format::Toon.encode_table(table).unwrap();
        if !table.is_empty() {
            assert!(
                toon.starts_with(&format!("[{}]{{", table.rows.len())),
                "{} is not tabular: {}",
                table.name,
                toon.lines().next().unwrap_or_default()
            );
        }
    }

    let bundle = Format::Toon.encode_bundle(&report.tables).unwrap();
    for table in report.tables.iter().filter(|t| !t.is_empty()) {
        assert!(
            bundle.contains(&format!("{}[{}]{{", table.name, table.rows.len())),
            "{} is not tabular inside the bundle",
            table.name
        );
    }

    // JSON stays an array of objects with the columns in declared order.
    // Asserted on the raw text rather than a parsed value: `serde_json::Value`
    // is a BTreeMap by default and would alphabetise the keys on the way back
    // in, which is precisely why the encoder streams instead of building one.
    let json = Format::Json.encode_bundle(&report.tables).unwrap();
    // anchored on the bundle key, not the earlier mention inside `tables`
    let log = json.split("\"nutrition_log\": [").nth(1).unwrap();
    let order = |key: &str| log.find(&format!("\"{key}\"")).unwrap();
    assert!(order("date") < order("logged_at"));
    assert!(order("logged_at") < order("energy_kcal"));
    assert!(order("date") < order("ai_generated"));
}

#[tokio::test]
async fn writing_a_bundle_still_produces_one_csv_file_per_table() {
    let server = stub().await;
    let report = run(&server, diary_only()).await;
    let dir = tempdir();

    report
        .write_to_dir(&dir, &[Format::Csv, Format::Toon], Layout::Bundle)
        .unwrap();

    assert!(dir.join("nutrition_log.csv").exists(), "csv cannot bundle");
    assert!(!dir.join("export.csv").exists());
    assert!(dir.join("export.toon").exists());
    assert!(!dir.join("nutrition_log.toon").exists());
    std::fs::remove_dir_all(&dir).ok();
}

/// A scratch directory keyed to the test binary's pid.
fn tempdir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("yazio-export-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn export_bytes() {
    let server = stub().await;
    let mut report = run(&server, diary_only()).await;
    let meta = &mut report.tables[0];
    for key in ["tool_version", "generated_at"] {
        let index = meta.columns.iter().position(|name| name == key).unwrap();
        meta.rows[0][index] = Cell::Null;
    }
    let mut csv = Vec::new();
    for table in &report.tables {
        Format::Csv.write_table(&mut csv, table).unwrap();
    }
    assert_eq!(csv, include_bytes!("fixtures/csv.txt"));
    assert_eq!(
        Format::Json.encode_bundle(&report.tables).unwrap(),
        include_str!("fixtures/json.txt")
    );
    assert_eq!(
        Format::Toon.encode_bundle(&report.tables).unwrap(),
        include_str!("fixtures/toon.txt")
    );
}

/// A selection that excludes the diary must not pay for the diary.
///
/// The diary is one request per logged day plus one per distinct product and
/// recipe — by far the most expensive part of an export. `--include weight`
/// used to issue all of them to produce a single table, because the fetch was
/// unconditional while every other dataset was gated.
#[tokio::test]
async fn a_selection_without_the_diary_does_not_fetch_it() {
    let server = stub().await;
    let report = run(&server, dataset::resolve(&[Dataset::Weight], &[]).0).await;

    let consumed_requests = server
        .received_requests()
        .await
        .unwrap_or_default()
        .iter()
        .filter(|r| r.url.path().contains("consumed-items"))
        .count();
    assert_eq!(consumed_requests, 0, "the diary was fetched anyway");

    // And the tables it feeds are still emitted, just empty.
    assert!(table(&report, "nutrition_log").rows.is_empty());
    assert!(table(&report, "products").rows.is_empty());
}

/// Asking for products implies the diary, because a product is only named in
/// order to quantify a diary entry.
#[tokio::test]
async fn asking_for_products_pulls_the_diary_back_in() {
    let server = stub().await;
    let report = run(&server, dataset::resolve(&[Dataset::Products], &[]).0).await;
    assert_eq!(table(&report, "nutrition_log").rows.len(), 1);
    assert_eq!(table(&report, "products").rows.len(), 1);
}

/// Reconciliation compares YAZIO's daily totals against entries this export
/// computed. With no diary there are no entries, so every day would be flagged
/// — a wall of warnings caused entirely by the user's own selection.
#[tokio::test]
async fn excluding_the_diary_does_not_flag_every_day_as_disagreeing() {
    let server = stub().await;
    let report = run(&server, dataset::resolve(&[Dataset::Weight], &[]).0).await;
    let warnings = table(&report, "warnings");
    // Other warnings are fine here — the stub does not mock every endpoint the
    // Weight dataset touches. What must not appear is a reconciliation note,
    // which would be caused purely by the user's own selection.
    let reconcile = warnings
        .rows
        .iter()
        .filter(|row| matches!(row.first(), Some(yazio_exporter::Cell::Str(p)) if p == "Reconcile"))
        .count();
    assert_eq!(
        reconcile, 0,
        "reconciled against an empty diary: {:?}",
        warnings.rows
    );
}

/// A diary day carrying a collection the exporter does not model must say so.
///
/// Anything else and a fourth kind of entry disappears with no trace, showing
/// up only as reconciliation noise indistinguishable from the edited-product
/// case that is expected and unfixable.
#[tokio::test]
async fn an_unmodelled_entry_collection_is_reported() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/v9/oauth/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "access_token": "token", "refresh_token": "refresh"
        })))
        .mount(&server)
        .await;
    // A day must be reported here or none is fetched in detail, and the
    // collection would never be seen.
    Mock::given(method("GET"))
        .and(path("/v9/user/consumed-items/nutrients-daily"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!([
            { "date": DATE, "energy": 0.0 }
        ])))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/v9/user/consumed-items"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "products": [],
            "recipe_portions": [],
            "simple_products": [{"type":"simple_product","date":DATE,"daytime":"lunch"}],
            // The shape of a kind YAZIO might add tomorrow.
            "meal_kits": [{ "id": "mk-1", "date": "2026-05-01 12:00:00" }],
            // Empty ones are not worth reporting.
            "future_things": [],
        })))
        .mount(&server)
        .await;

    let report = run(&server, dataset::resolve(&[Dataset::Diary], &[]).0).await;
    let warnings = table(&report, "warnings");
    let text = format!("{:?}", warnings.rows);
    assert!(!text.contains("unmodelled field"));
    assert!(
        text.contains("meal_kits"),
        "unmodelled collection not reported: {text}"
    );
    assert!(
        !text.contains("future_things"),
        "an empty collection is noise"
    );
}

/// `--strict` exists to catch requests that failed. Reconciliation notes are
/// not failures: the README predicts roughly 1% of days on a multi-year
/// account, so counting them made the flag fire on every healthy export.
#[tokio::test]
async fn reconciliation_notes_are_not_counted_as_failures() {
    let server = stub().await;
    let report = run(&server, diary_only()).await;

    // The stub's day reconciles, so start from a run that is clean either way.
    assert_eq!(report.stats.failures, 0);
    assert!(report.stats.failures <= report.stats.warnings);
}

#[tokio::test]
async fn skipping_product_details_does_not_report_missing_calories() {
    let report = run(&stub().await, BTreeSet::from([Dataset::Diary])).await;
    assert_eq!(report.stats.warnings, 0);
    assert_eq!(report.stats.entries, 1);
    assert_eq!(report.stats.products, 0);
}

#[tokio::test]
async fn activity_on_days_without_food_reaches_both_summaries() {
    let server = MockServer::start().await;
    for (route, response) in [
        ("/v9/oauth/token", json!({"access_token":"token"})),
        ("/v9/user/consumed-items/nutrients-daily", json!([])),
        (
            "/v9/user/exercises/summary-daily",
            json!([{"date":DATE,"steps":1234,"energy":44}]),
        ),
        (
            "/v9/user/exercises",
            json!({"activity":{"steps":234},"training":[{"name":"swim"}]}),
        ),
    ] {
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(200).set_body_json(response))
            .mount(&server)
            .await;
    }
    let report = run(&server, BTreeSet::from([Dataset::Activity])).await;
    assert_eq!(report.stats.warnings, 0);
    assert_eq!(
        table(&report, "daily_summary").rows[0][6..8],
        [Cell::Int(1234), Cell::Int(44)]
    );
    assert_eq!(
        table(&report, "daily_activity").rows[0][1..3],
        [Cell::Int(1234), Cell::Int(44)]
    );
    assert_eq!(table(&report, "exercises").rows.len(), 1);
}

#[tokio::test]
async fn concurrent_expirations_share_one_refresh() {
    let server = stub().await;
    Mock::given(path("/v9/user"))
        .and(header("authorization", "Bearer token"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    Mock::given(path("/v9/oauth/token"))
        .and(body_partial_json(json!({"grant_type":"refresh_token"})))
        .respond_with(
            ResponseTemplate::new(200)
                .set_delay(Duration::from_millis(40))
                .set_body_json(json!({"access_token":"new"})),
        )
        .with_priority(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/v9/user"))
        .and(header("authorization", "Bearer new"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"registration_date":DATE})))
        .mount(&server)
        .await;
    let client = Client::with_base(server.uri());
    client.login("user@example.com", "secret").await.unwrap();
    let (a, b) = join!(client.user(), client.user());
    assert!(a.is_ok() && b.is_ok());
}

#[test]
fn csv_bundle_returns_an_error() {
    assert!(matches!(
        Format::Csv.encode_bundle(&[]),
        Err(Error::CsvBundle)
    ));
}
