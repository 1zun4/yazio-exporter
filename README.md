# yazio-exporter

Export your [YAZIO](https://www.yazio.com/) food diary and body data to CSV,
JSON or [TOON](https://github.com/toon-format/toon).

Not affiliated with YAZIO. The API is undocumented and could break at any time.

![Export run](docs/export.png)

## Install

```sh
cargo install yazio-exporter
```

## Usage

```sh
# full account history into ./export
yazio-exporter -e you@example.com -p 'secret' --out export

# date range using environment variables, multiple formats
export YAZIO_EMAIL=you@example.com
export YAZIO_PASSWORD=secret
yazio-exporter --from 2026-01-01 --to 2026-12-31 --format csv,json,toon --out 2026

# skip per-day goals and feelings for a much faster run
yazio-exporter --exclude goals,feelings --out export

# single dataset
yazio-exporter --include weight --format toon --out export
```

With no dates, it exports from your registration date up to today. `goals` and
`feelings` cost one request per logged day each; everything outside the diary
costs one request in total.

![Help output](docs/help.png)

## Output

Tables join on `date`, `product_id` and `recipe_id`. By default (`--layout auto`),
CSV writes one file per table while JSON and TOON write a single bundle
(`export.json`, `export.toon`) using TOON's compact tabular form:

```
nutrition_log[380]{date,logged_at,meal,product,energy_kcal,carbs_g,...}:
  2026-08-01,"2026-08-01 13:03:19",lunch,Eiweissbrot,307.44,17.64,...
```

| table | one row per | notes |
|---|---|---|
| `meta` | export | tool and API version, range, counts |
| `tables` | table | name, row count and column schema |
| `nutrition_log` | diary entry | nutrients already scaled by amount eaten |
| `daily_summary` | day in range | YAZIO's daily totals plus computed micronutrients |
| `meal_summary` | day × meal | nutrient breakdown per meal |
| `daily_goals` | day × variant | `effective` and `unmodified` targets |
| `daily_activity` | day | steps, distance, duration, active energy |
| `exercises` | workout | logged training sessions |
| `weight` | weigh-in | |
| `body_values` | measurement | empty, only weight is available |
| `feelings` | day | daily note and mood tags |
| `streak` | day | which meals were logged |
| `products` | food | nutrients per **one** base unit (1 g or 1 ml) |
| `product_servings` | food × serving | e.g. one slice = 30 g |
| `recipes` | recipe | nutrients per portion |
| `recipe_ingredients` | recipe × ingredient | |
| `recipe_instructions` | recipe × step | |
| `settings`, `profile`, `subscriptions` | | account-level |
| `fasting_history` | fasting session | start and end |
| `fasting_periods` | template slot | `slot` indexes the repeating schedule |
| `fasting_patches` | occurrence | `occurrence` counts repetitions |
| `warnings` | failure or note | only request failures affect `--strict` |

Nutrient columns are pruned to nutrients present in your data and converted to
standard units (`energy_kcal`, `carbs_g`, `sodium_mg`, `folate_ug`). Missing
columns or empty cells mean unrecorded, not zero. Days whose recomputed totals
differ from YAZIO's stored totals by more than 0.5% (usually from edited food
entries) are noted in `warnings`.

## As a library

```rust
let client = yazio_exporter::Client::new();
client.login("you@example.com", "secret").await?;

let report = yazio_exporter::export(&client, &Default::default(), |_| {}).await?;
report.write_to_dir(
    "export".as_ref(),
    &[yazio_exporter::Format::Json],
    yazio_exporter::Layout::Auto,
)?;
```

Read tables in memory with `report.table("daily_summary")`.

## Credits

Built on [funmelon64/Yazio-Exporter](https://github.com/funmelon64/Yazio-Exporter)
and [tobintax/yazio-csv-exporter](https://github.com/tobintax/yazio-csv-exporter),
with endpoints mapped from
[yazio-community/yazio-api-specification](https://github.com/yazio-community/yazio-api-specification).

## License

MIT
