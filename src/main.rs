use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use indicatif::{ProgressBar, ProgressStyle};
use yazio_exporter::{Client, ExportOptions, Format, Progress, export};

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

    /// Directory to write the files into.
    #[arg(short, long, default_value = ".", value_name = "DIR")]
    out: PathBuf,

    /// Maximum number of concurrent requests.
    #[arg(short, long, default_value_t = 8)]
    concurrency: usize,

    /// Skip steps and activity data.
    #[arg(long)]
    no_activity: bool,

    /// Skip water-intake data.
    #[arg(long)]
    no_water: bool,

    #[arg(long, env = "YAZIO_BASE", default_value_t = yazio_exporter::DEFAULT_BASE.to_owned(), hide = true)]
    base: String,
}

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> yazio_exporter::Result<()> {
    let cli = Cli::parse();

    let mut client = Client::with_base(cli.base);

    let spinner = ProgressBar::new_spinner();
    spinner.set_message("Logging in…");
    spinner.enable_steady_tick(std::time::Duration::from_millis(120));
    client.login(&cli.email, &cli.password).await?;
    spinner.finish_and_clear();

    let opts = ExportOptions {
        from: cli.from,
        to: cli.to,
        formats: cli.format,
        activity: !cli.no_activity,
        water: !cli.no_water,
        concurrency: cli.concurrency,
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

    report.write_to_dir(&cli.out)?;

    if report.days == 0 {
        println!("No logged days found in the selected range.");
    } else {
        println!(
            "Exported {} day(s), {} food entries and {} products to {}/",
            report.days,
            report.entries,
            report.products,
            cli.out.display()
        );
    }
    Ok(())
}
