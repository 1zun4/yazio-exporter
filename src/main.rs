use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use yazio_exporter::{DEFAULT_BASE, Result, api::API_VERSION};

use clap::Parser;
use indicatif::{ProgressBar, ProgressStyle};
use yazio_exporter::{Client, Dataset, ExportOptions, Format, Layout, Progress, dataset, export};

/// Export your YAZIO food diary to CSV, JSON or TOON.
#[derive(Parser)]
#[command(name = "yazio-exporter", version, about)]
struct Cli {
    /// Account email.
    #[arg(short, long, env = "YAZIO_EMAIL")]
    email: String,

    /// Account password.
    #[arg(short, long, env = "YAZIO_PASSWORD", hide_env_values = true)]
    password: String,

    /// Start date, inclusive [default: account registration date].
    #[arg(long, value_name = "YYYY-MM-DD")]
    from: Option<String>,

    /// End date, inclusive [default: today].
    #[arg(long, value_name = "YYYY-MM-DD")]
    to: Option<String>,

    /// Output formats; repeat or comma-separate for several.
    #[arg(short, long, value_enum, default_value = "csv", value_delimiter = ',')]
    format: Vec<Format>,

    /// How tables are spread across files. `auto` writes one CSV file per
    /// table and a single bundled document for JSON and TOON.
    #[arg(short, long, value_enum, default_value = "auto")]
    layout: Layout,

    /// Directory to write the files into.
    #[arg(short, long, default_value = ".", value_name = "DIR")]
    out: PathBuf,

    /// Maximum number of concurrent requests.
    #[arg(short, long, default_value_t = 8)]
    concurrency: usize,

    /// Export only these datasets; comma-separate for several.
    /// Defaults to all of them.
    #[arg(long, value_enum, value_delimiter = ',')]
    include: Vec<Dataset>,

    /// Skip these datasets. `goals` and `feelings` cost one request per logged
    /// day each, so excluding them speeds up a long export considerably.
    #[arg(long, value_enum, value_delimiter = ',')]
    exclude: Vec<Dataset>,

    /// Blank the profile fields that identify the account (email, name, uuid).
    #[arg(long)]
    redact: bool,

    /// Deprecated: use `--exclude activity`.
    #[arg(long, hide = true)]
    no_activity: bool,

    /// Deprecated: use `--exclude water`.
    #[arg(long, hide = true)]
    no_water: bool,

    /// Exit non-zero if any request failed.
    #[arg(long)]
    strict: bool,

    /// Fetch every day in the range, not just days YAZIO reports as logged.
    /// Much slower; use if you suspect days are missing.
    #[arg(long)]
    all_days: bool,

    #[arg(long, env = "YAZIO_BASE", default_value_t = DEFAULT_BASE.to_owned(), hide = true)]
    base: String,

    /// API version to prefix every path with. Only change this if v9 stops
    /// answering; newer versions also check `--user-agent`.
    #[arg(long, env = "YAZIO_API_VERSION", default_value = API_VERSION, hide = true)]
    api_version: String,

    /// `User-Agent` to send. Newer API versions reject unrecognised ones.
    #[arg(long, hide = true)]
    user_agent: Option<String>,
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<ExitCode> {
    let cli = Cli::parse();

    let mut client = Client::with_base(cli.base).api_version(&cli.api_version);
    if let Some(user_agent) = &cli.user_agent {
        client = client.user_agent(user_agent)?;
    }

    let spinner = ProgressBar::new_spinner();
    spinner.set_message("Logging in…");
    spinner.enable_steady_tick(Duration::from_millis(120));
    client.login(&cli.email, &cli.password).await?;
    spinner.finish_and_clear();

    let mut exclude = cli.exclude.clone();
    for (flag, deprecated, dataset) in [
        ("--no-activity", cli.no_activity, Dataset::Activity),
        ("--no-water", cli.no_water, Dataset::Water),
    ] {
        if deprecated {
            eprintln!("warning: {flag} is deprecated; use --exclude {dataset:?}");
            exclude.push(dataset);
        }
    }
    let (datasets, forced) = dataset::resolve(&cli.include, &exclude);
    for dataset in forced {
        eprintln!("warning: {dataset:?} was re-enabled: another selected dataset needs it");
    }

    let opts = ExportOptions {
        from: cli.from,
        to: cli.to,
        datasets,
        all_days: cli.all_days,
        redact: cli.redact,
        concurrency: cli.concurrency.clamp(1, 64),
    };

    let bar = ProgressBar::new(1);
    bar.set_style(
        ProgressStyle::with_template("{msg:24} [{bar:30.cyan/blue}] {pos}/{len}")
            .unwrap()
            .progress_chars("=> "),
    );
    let mut phase = "";
    let report = export(
        &client,
        &opts,
        |Progress {
             phase: p,
             done,
             total,
         }| {
            if p != phase {
                phase = p;
                bar.set_message(p);
            }
            bar.set_length(total.max(1) as u64);
            bar.set_position(done as u64);
        },
    )
    .await?;
    bar.finish_and_clear();

    report.write_to_dir(&cli.out, &cli.format, cli.layout)?;

    let stats = report.stats;
    if !opts.datasets.contains(&Dataset::Diary) {
        println!("Exported selected datasets to {}/", cli.out.display());
    } else if stats.days == 0 {
        println!("No logged days found in the selected range.");
    } else {
        println!(
            "Exported {} day(s), {} food entries and {} products to {}/",
            stats.days,
            stats.entries,
            stats.products,
            cli.out.display()
        );
    }
    // Said separately, because they mean different things. Reconciliation
    // notes are expected on any multi-year account and nothing failed to
    // produce them; calling them failures made --strict useless.
    if stats.failures > 0 {
        eprintln!(
            "warning: {} request(s) failed; see the warnings table",
            stats.failures
        );
    }
    let observations = stats.warnings - stats.failures;
    if observations > 0 {
        eprintln!("note: {observations} observation(s) about the data; see the warnings table");
    }
    if cli.strict && stats.failures > 0 {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}
