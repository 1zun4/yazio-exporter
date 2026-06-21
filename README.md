# yazio-exporter

A command-line tool to export your [YAZIO](https://www.yazio.com/) food diary to
CSV, JSON or [TOON](https://github.com/toon-format/toon).

Log in with your YAZIO account, pick a date range, and get three reports: every
logged food entry with its macros, a per-day summary, and calories per meal. The
per-entry macros are computed locally and match YAZIO's own daily totals.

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

Credentials are required, either through `--email`/`--password` or the
`YAZIO_EMAIL`/`YAZIO_PASSWORD` environment variables. With no dates, it exports
from your registration date up to today.

```
  -e, --email <EMAIL>        [env: YAZIO_EMAIL]
  -p, --password <PASSWORD>  [env: YAZIO_PASSWORD]
      --from <YYYY-MM-DD>    start date [default: registration date]
      --to <YYYY-MM-DD>      end date [default: today]
  -f, --format <FORMAT>      csv, json, toon (repeatable) [default: csv]
  -o, --out <DIR>           output directory [default: .]
  -c, --concurrency <N>      concurrent requests [default: 8]
      --no-activity          skip steps/activity
      --no-water             skip water intake
```

## Output

Three reports, written in each requested format (`.csv`, `.json`, `.toon`):

- `nutrition_log` — one row per food entry (date, time, meal, product,
  producer, amount, energy/protein/fat/carbs).
- `daily_summary` — YAZIO's daily totals plus energy goal, steps, activity
  and water.
- `meal_summary` — calories per meal per day.

Recipe portions are listed but not broken down into macros (they're still counted
in `daily_summary`).

## As a library

```rust
let mut client = yazio_exporter::Client::new();
client.login("you@example.com", "secret").await?;
let report = yazio_exporter::export(&client, &Default::default(), |_| {}).await?;
report.write_to_dir("export".as_ref())?;
```

## Credits

Built on the work of two earlier projects:

- [funmelon64/Yazio-Exporter](https://github.com/funmelon64/Yazio-Exporter) —
  reverse-engineered the YAZIO API.
- [tobintax/yazio-csv-exporter](https://github.com/tobintax/yazio-csv-exporter) —
  the original CSV layout and macro calculations.

## License

MIT
