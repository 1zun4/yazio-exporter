# yazio-exporter

A command-line tool to export your [YAZIO](https://www.yazio.com/) account to
CSV, JSON or [TOON](https://github.com/toon-format/toon).

Log in, pick a date range, and get your whole account as a set of related
tables: every diary entry with its full nutrient breakdown, per-meal and
per-day totals, the food and recipe database behind them, weight and body
measurements, activity, goals, streaks and more.

Not affiliated with YAZIO. The API is undocumented and could break at any time.

## Install

```sh
cargo install yazio-exporter
```

## Usage

```sh
# everything you've ever logged, into ./export
yazio-exporter --email you@example.com --password 'secret' --out export

# pick one or more formats
yazio-exporter -e you@example.com -p secret --format json,toon --out export

# or pass credentials via the environment
export YAZIO_EMAIL=you@example.com
export YAZIO_PASSWORD=secret
yazio-exporter --from 2025-01-01 --to 2025-12-31 --out 2025
```

With no dates, it exports from your registration date up to today.

```
  -e, --email <EMAIL>        [env: YAZIO_EMAIL]
  -p, --password <PASSWORD>  [env: YAZIO_PASSWORD]
      --from <YYYY-MM-DD>    start date [default: registration date]
      --to <YYYY-MM-DD>      end date [default: today]
  -f, --format <FORMAT>      csv, json, toon (repeatable) [default: csv]
  -l, --layout <LAYOUT>      auto, files, bundle, both [default: auto]
  -o, --out <DIR>            output directory [default: .]
  -c, --concurrency <N>      concurrent requests [default: 8]
      --include <DATASETS>   export only these [default: all]
      --exclude <DATASETS>   skip these
      --redact               blank identifying profile fields
      --strict               exit non-zero if any request failed (not for data notes)
      --all-days             fetch every day, not just days YAZIO reports
```

### Datasets

All are on by default. `--exclude` is mostly about speed: `goals` and
`feelings` cost one request per logged day each and dominate the runtime of a
multi-year export, whereas everything outside the diary costs one request in
total.

`diary`, `products`, `recipes`, `activity`, `water`, `goals`, `weight`,
`body-values`, `feelings`, `streak`, `account`, `fasting`.

```sh
# a fast run: skip the two per-day extras
yazio-exporter --exclude goals,feelings --out export

# just the weight history
yazio-exporter --include weight --format json --out export
```

## Output

The export is a set of tables that join on `date`, `product_id` and
`recipe_id`. How they land on disk depends on `--layout`, which defaults to
`auto`: **CSV gets one file per table**, while **JSON and TOON get a single
bundled document** (`export.json`, `export.toon`) holding every table.

The bundle matters for TOON in particular. Because each table is a uniform
block of scalars, TOON encodes it in its compact tabular form — the column
names appear once, as a header, rather than being repeated on every row:

```
nutrition_log[380]{date,logged_at,meal,product,energy_kcal,carbs_g,...}:
  2026-08-01,"2026-08-01 13:03:19",lunch,Eiweissbrot,307.44,17.64,...
```

Normalising the food database out into its own table matters for the same
reason: a product's name, category and 40-odd nutrients are written once in
`products`, not repeated on each of the thousands of rows that reference it.

| table | one row per | notes |
|---|---|---|
| `meta` | export | tool and API version, range, counts |
| `tables` | table | the index: name, row count, columns |
| `nutrition_log` | diary entry | totals already scaled by the amount eaten |
| `daily_summary` | day in range | YAZIO's own daily totals, plus computed micronutrients |
| `meal_summary` | day × meal | full nutrient breakdown per meal |
| `daily_goals` | day × variant | `effective` and `unmodified` targets |
| `daily_activity` | day | steps, distance, duration, active energy |
| `exercises` | workout | logged training sessions |
| `weight` | weigh-in | |
| `body_values` | measurement | empty, only weight is available |
| `feelings` | day | the daily note and mood tags |
| `streak` | day | which meals were logged |
| `products` | food | nutrients **per one base unit** — see below |
| `product_servings` | food × serving | e.g. one slice = 30 g |
| `recipes` | recipe | nutrients **per portion** |
| `recipe_ingredients` | recipe × ingredient | |
| `recipe_instructions` | recipe × step | |
| `settings`, `profile`, `subscriptions` | | account-level |
| `fasting_history` | fasting session | start and end |
| `fasting_periods` | template slot | `slot` indexes the repeating schedule |
| `fasting_patches` | occurrence | `occurrence` counts repetitions, independent of `slot` |
| `warnings` | failed request or data note | only failures affect `--strict` |

### Nutrients

Columns are pruned to the nutrients your data actually contains. YAZIO omits
nutrients it has no figure for rather than reporting them as zero, so **a
missing column means no food in this export recorded that nutrient** — not that
the value was zero. A column that is present but empty on a given row means the
same thing for that one food.

Values are converted to the unit each nutrient is normally quoted in and named
accordingly: `energy_kcal`, `carbs_g`, `sodium_mg`, `folate_ug`. YAZIO itself
reports every mass nutrient in grams per one base unit.

That per-base-unit detail is the one thing worth knowing if you use the
`products` table directly: nutrients there are per **one** gram or millilitre,
not per 100. Olive oil reads `8.22` kcal. `nutrition_log` has already done the
multiplication for you.

### Checking the numbers

Every run reconciles its own arithmetic against YAZIO's daily totals and
records any day that disagrees by more than 0.5% in the `warnings` table. A
clean `warnings` table means the per-entry figures add up to what the app shows.

A handful of flagged days is normal, and not something the exporter can fix.
YAZIO stores a day's totals as they were when you logged the food, whereas this
tool recomputes them from the food database as it stands today — so any entry
whose product has since been edited or corrected will differ. On a four-year
account expect this on the order of 1% of days. A *sudden* wall of them means
something else went wrong.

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

`Report` also exposes the tables directly, so you can consume them without
going through a file: `report.table("daily_summary")`.

## Upgrading from 0.1

The output changed shape:

- Three reports became the table set above; `--layout files` gets you back to
  one file per table for every format.
- `nutrition_log`'s `time` column is now `logged_at` — it always held a full
  timestamp, not a time.
- Nutrient columns follow one canonical order everywhere
  (`energy_kcal, carbs_g, protein_g, fat_g, …`), where `nutrition_log`
  previously ordered them energy, protein, fat, carbs.
- `daily_summary` keeps its nine original columns and gains micronutrients, a
  row for every day in the range rather than only logged days, and empty cells
  instead of zeros where nothing was recorded.
- Recipe entries carry real macros. They previously read `0` — which also means
  any meal containing a recipe was undercounted in `meal_summary`.
- Quick-added entries have an empty `amount` rather than `0`; their nutrients
  are the total, as there is no base unit to scale.
- `--no-activity` and `--no-water` still work but are deprecated in favour of
  `--exclude activity,water`.

## Credits

Built on the work of two earlier projects:

- [funmelon64/Yazio-Exporter](https://github.com/funmelon64/Yazio-Exporter) —
  reverse-engineered the YAZIO API.
- [tobintax/yazio-csv-exporter](https://github.com/tobintax/yazio-csv-exporter) —
  the original CSV layout and macro calculations.

The wider endpoint surface was mapped with reference to
[yazio-community/yazio-api-specification](https://github.com/yazio-community/yazio-api-specification).

## License

MIT
