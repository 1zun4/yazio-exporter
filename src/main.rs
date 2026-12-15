use std::env::var_os;
use std::fs::metadata;
use std::io::{IsTerminal, stderr, stdout};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::builder::styling::{AnsiColor, Style, Styles};
use clap::{ArgAction, Parser, ValueEnum};
use console::{Term, measure_text_width, set_colors_enabled, set_colors_enabled_stderr, style};
use indicatif::{HumanBytes, HumanCount, ProgressBar, ProgressStyle};
use yazio_exporter::{
    Client, DEFAULT_BASE, Dataset, ExportOptions, Format, Layout, Progress, Report, Result,
    api::API_VERSION, dataset, export,
};

fn heading() -> String {
    format!(
        "{}  {}  {}",
        style(" YAZIO ").black().on_cyan().bold(),
        style("Exporter").bold(),
        style(concat!("v", env!("CARGO_PKG_VERSION"))).dim()
    )
}

fn help_styles() -> Styles {
    let accent = AnsiColor::Cyan.on_default().bold();
    Styles::styled()
        .header(accent)
        .usage(accent)
        .literal(AnsiColor::Green.on_default().bold())
        .placeholder(Style::new().dimmed())
}

fn dataset_name(dataset: Dataset) -> String {
    dataset.to_possible_value().unwrap().get_name().to_owned()
}

fn examples() -> String {
    let names = dataset::ALL.map(dataset_name);
    let datasets = names
        .chunks(6)
        .map(|row| row.join(", "))
        .collect::<Vec<_>>()
        .join(",\n  ");
    let bin = style("yazio-exporter").green().bold();
    format!(
        "{}\n  {datasets}\n\n{}\n  {bin} --format csv,json --out export\n  {bin} --include weight --from 2026-01-01 --format toon",
        style("Datasets:").cyan().bold(),
        style("Examples:").cyan().bold()
    )
}

fn display_dir(path: &Path) -> String {
    let raw = path.display().to_string();
    if raw == "/" || raw.ends_with('/') {
        raw
    } else {
        format!("{raw}/")
    }
}

/// Export your YAZIO food diary to CSV, JSON or TOON.
#[derive(Parser)]
#[command(
    name = "yazio-exporter",
    version,
    about,
    styles = help_styles(),
    before_help = heading(),
    after_help = examples(),
    help_template = "{before-help}{about}\n\n{usage-heading} {usage}\n\n{all-args}{after-help}",
    override_usage = "yazio-exporter [OPTIONS]",
    hide_possible_values = true,
    disable_help_flag = true,
    disable_version_flag = true
)]
struct Cli {
    /// Account email.
    #[arg(
        short,
        long,
        env = "YAZIO_EMAIL",
        hide_env_values = true,
        help_heading = "Account"
    )]
    email: String,

    /// Account password.
    #[arg(
        short,
        long,
        env = "YAZIO_PASSWORD",
        hide_env_values = true,
        help_heading = "Account"
    )]
    password: String,

    /// Start date, inclusive [default: account registration date].
    #[arg(
        long,
        value_name = "DATE",
        help_heading = "Selection",
        help = "First day, YYYY-MM-DD (default: registration)"
    )]
    from: Option<String>,

    /// End date, inclusive [default: today].
    #[arg(
        long,
        value_name = "DATE",
        help_heading = "Selection",
        help = "Last day, YYYY-MM-DD (default: today)"
    )]
    to: Option<String>,

    /// Export only these datasets; comma-separate for several.
    /// Defaults to all of them.
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        value_name = "DATASETS",
        help_heading = "Selection",
        help = "Export only these datasets"
    )]
    include: Vec<Dataset>,

    /// Skip these datasets. `goals` and `feelings` cost one request per logged
    /// day each, so excluding them speeds up a long export considerably.
    #[arg(
        long,
        value_enum,
        value_delimiter = ',',
        value_name = "DATASETS",
        help_heading = "Selection",
        help = "Skip these datasets"
    )]
    exclude: Vec<Dataset>,

    /// Fetch every day in the range, not just days YAZIO reports as logged.
    /// Much slower; use if you suspect days are missing.
    #[arg(
        long,
        help_heading = "Selection",
        help = "Fetch details even on days without food logs"
    )]
    all_days: bool,

    /// Output formats; repeat or comma-separate for several.
    #[arg(
        short,
        long,
        value_enum,
        default_value = "csv",
        value_delimiter = ',',
        help_heading = "Output",
        help = "csv, json, toon (comma-separated)"
    )]
    format: Vec<Format>,

    /// How tables are spread across files. `auto` writes one CSV file per
    /// table and a single bundled document for JSON and TOON.
    #[arg(
        short,
        long,
        value_enum,
        default_value = "auto",
        help_heading = "Output",
        help = "auto, files, bundle or both"
    )]
    layout: Layout,

    /// Directory to write the files into.
    #[arg(
        short,
        long,
        default_value = ".",
        value_name = "DIR",
        help_heading = "Output",
        help = "Destination directory"
    )]
    out: PathBuf,

    /// Blank the profile fields that identify the account (email, name, uuid).
    #[arg(
        long,
        help_heading = "Output",
        help = "Blank identifying profile fields"
    )]
    redact: bool,

    /// Maximum number of concurrent requests.
    #[arg(
        short,
        long,
        default_value_t = 8,
        value_name = "N",
        help_heading = "Options",
        help = "Concurrent requests (1 to 64)"
    )]
    concurrency: usize,

    /// Exit non-zero if any request failed.
    #[arg(long, help_heading = "Options")]
    strict: bool,

    #[arg(
        short,
        long,
        action = ArgAction::HelpShort,
        help_heading = "Options",
        help = "Print help"
    )]
    help: Option<bool>,

    #[arg(
        short = 'V',
        long,
        action = ArgAction::Version,
        help_heading = "Options",
        help = "Print version"
    )]
    version: Option<bool>,

    /// Deprecated: use `--exclude activity`.
    #[arg(long, hide = true)]
    no_activity: bool,

    /// Deprecated: use `--exclude water`.
    #[arg(long, hide = true)]
    no_water: bool,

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

struct Phase {
    name: &'static str,
    done: usize,
    total: usize,
    started: Instant,
}

struct ProgressUi {
    bar: ProgressBar,
    spinner: ProgressStyle,
    progress: ProgressStyle,
    interactive: bool,
    phase: Option<Phase>,
}

impl ProgressUi {
    fn new(interactive: bool) -> Self {
        let ticks = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏", " "];
        let spinner =
            ProgressStyle::with_template("  {spinner:.cyan}  {msg:14.bold} {elapsed:.dim}")
                .unwrap()
                .tick_strings(&ticks);
        let progress = ProgressStyle::with_template(if Term::stderr().size().1 >= 60 {
            "  {spinner:.cyan}  {msg:14.bold} {wide_bar:.cyan/dim}  {human_pos}/{human_len}  {elapsed:.dim}  "
        } else {
            "  {spinner:.cyan}  {msg:.bold}  {human_pos}/{human_len}"
        })
        .unwrap()
        .tick_strings(&ticks)
        .progress_chars("━╸─");
        let bar = if interactive {
            let bar = ProgressBar::new_spinner();
            bar.enable_steady_tick(Duration::from_millis(80));
            bar
        } else {
            ProgressBar::hidden()
        };
        Self {
            bar,
            spinner,
            progress,
            interactive,
            phase: None,
        }
    }

    fn start(&mut self, name: &'static str, total: usize) {
        self.complete_phase();
        self.bar.reset();
        self.bar.set_message(name);
        self.bar.set_length(total.max(1) as u64);
        self.bar.set_style(if total > 1 {
            self.progress.clone()
        } else {
            self.spinner.clone()
        });
        self.phase = Some(Phase {
            name,
            done: 0,
            total,
            started: Instant::now(),
        });
    }

    fn update(&mut self, event: Progress) {
        if event.total == 0 {
            return;
        }
        if self.phase.as_ref().map(|p| p.name) != Some(event.phase) {
            self.start(event.phase, event.total);
        }
        if let Some(phase) = &mut self.phase {
            phase.done = event.done;
        }
        self.bar.set_position(event.done as u64);
    }

    fn complete_phase(&mut self) {
        let Some(phase) = self.phase.take() else {
            return;
        };
        if !self.interactive {
            return;
        }
        let elapsed = format!("{:.1}s", phase.started.elapsed().as_secs_f64());
        let detail = if phase.total > 1 {
            format!(
                "{}/{}",
                HumanCount(phase.done as u64),
                HumanCount(phase.total as u64)
            )
        } else {
            String::new()
        };
        self.bar.println(format!(
            "  {}  {:<14} {:>11}  {}",
            style("✓").for_stderr().green(),
            phase.name,
            style(detail).for_stderr().dim(),
            style(format!("{elapsed:>6}")).for_stderr().dim()
        ));
    }

    fn finish(mut self) {
        self.complete_phase();
        self.bar.finish_and_clear();
    }
}

impl Drop for ProgressUi {
    fn drop(&mut self) {
        self.bar.finish_and_clear();
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    if var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        set_colors_enabled(false);
        set_colors_enabled_stderr(false);
    }
    match run().await {
        Ok(code) => code,
        Err(err) => {
            eprintln!("{} {err}", style("error:").for_stderr().bold().red());
            ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<ExitCode> {
    let cli = Cli::parse();

    let mut client = Client::with_base(&cli.base).api_version(&cli.api_version);
    if let Some(user_agent) = &cli.user_agent {
        client = client.user_agent(user_agent)?;
    }

    let interactive = stdout().is_terminal() && stderr().is_terminal();

    let mut exclude = cli.exclude.clone();
    for (flag, deprecated, dataset) in [
        ("--no-activity", cli.no_activity, Dataset::Activity),
        ("--no-water", cli.no_water, Dataset::Water),
    ] {
        if deprecated {
            let name = dataset_name(dataset);
            eprintln!(
                "{} {flag} is deprecated; use --exclude {name}",
                style("warning:").for_stderr().yellow().bold()
            );
            exclude.push(dataset);
        }
    }
    let (datasets, forced) = dataset::resolve(&cli.include, &exclude);
    for dataset in forced {
        let name = dataset_name(dataset);
        eprintln!(
            "{} {name} was re-enabled: another selected dataset needs it",
            style("warning:").for_stderr().yellow().bold()
        );
    }

    let opts = ExportOptions {
        from: cli.from.clone(),
        to: cli.to.clone(),
        datasets,
        all_days: cli.all_days,
        redact: cli.redact,
        concurrency: cli.concurrency.clamp(1, 64),
    };

    if interactive {
        println!("\n  {}\n", heading());
    }
    let started = Instant::now();
    let mut ui = ProgressUi::new(interactive);
    ui.start("Signing in", 1);
    client.login(&cli.email, &cli.password).await?;

    let report = export(&client, &opts, |event| ui.update(event)).await?;
    report.write_to_dir(&cli.out, &cli.format, cli.layout)?;
    ui.finish();

    let stats = report.stats;
    let observations = stats.warnings - stats.failures;
    if interactive {
        cli.summary(&report, &opts, started.elapsed());
        if stats.failures > 0 {
            eprintln!(
                "  {}  {} request(s) failed; see the warnings table",
                style("!").for_stderr().yellow().bold(),
                stats.failures
            );
        }
        if observations > 0 {
            eprintln!(
                "  {}  {observations} observation(s) about the data; see the warnings table",
                style("i").for_stderr().cyan().bold()
            );
        }
        if stats.failures > 0 || observations > 0 {
            eprintln!();
        }
    } else {
        if !opts.datasets.contains(&Dataset::Diary) {
            println!("Exported selected datasets to {}", display_dir(&cli.out));
        } else if stats.days == 0 {
            println!("No logged days found in the selected range.");
        } else {
            println!(
                "Exported {} day(s), {} food entries and {} products to {}",
                stats.days,
                stats.entries,
                stats.products,
                display_dir(&cli.out)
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
        if observations > 0 {
            eprintln!("note: {observations} observation(s) about the data; see the warnings table");
        }
    }
    if cli.strict && stats.failures > 0 {
        return Ok(ExitCode::FAILURE);
    }
    Ok(ExitCode::SUCCESS)
}

impl Cli {
    fn summary(&self, report: &Report, opts: &ExportOptions, elapsed: Duration) {
        let stats = report.stats;
        let status = if stats.failures > 0 {
            style("!  Partial export").yellow()
        } else {
            style("✓  Export complete").green()
        };
        println!(
            "\n  {}  {}",
            status.bold(),
            style(format!("{:.1}s", elapsed.as_secs_f64())).dim()
        );
        let mut totals = Vec::new();
        for (dataset, count, singular, plural) in [
            (Dataset::Diary, stats.days, "logged day", "logged days"),
            (Dataset::Diary, stats.entries, "food entry", "food entries"),
            (Dataset::Products, stats.products, "product", "products"),
            (Dataset::Recipes, stats.recipes, "recipe", "recipes"),
            (
                Dataset::Weight,
                report.table("weight").map_or(0, |t| t.rows.len()),
                "weigh-in",
                "weigh-ins",
            ),
        ] {
            if opts.datasets.contains(&dataset)
                && (count > 0 || !matches!(dataset, Dataset::Recipes | Dataset::Products))
            {
                let label = if count == 1 { singular } else { plural };
                totals.push(format!(
                    "{} {label}",
                    style(HumanCount(count as u64)).bold()
                ));
            }
        }
        if !totals.is_empty() {
            let width = usize::from(Term::stdout().size().1).saturating_sub(6);
            let mut line = String::new();
            for total in totals {
                if !line.is_empty() {
                    if measure_text_width(&line) + 3 + measure_text_width(&total) > width {
                        println!("     {line}");
                        line.clear();
                    } else {
                        line.push_str(&format!(" {} ", style("·").dim()));
                    }
                }
                line.push_str(&total);
            }
            println!("     {line}");
        }
        let mut outputs = Vec::new();
        for format in &self.format {
            let (files, bundle) = format.resolve(self.layout);
            let name = format.extension().to_uppercase();
            if files {
                outputs.push((
                    name.clone(),
                    display_dir(&self.out),
                    format!("{} files", report.tables.len()),
                ));
            }
            if bundle {
                let path = self.out.join(format!("export.{}", format.extension()));
                let meta = metadata(&path)
                    .map(|m| HumanBytes(m.len()).to_string())
                    .unwrap_or_default();
                outputs.push((name, path.display().to_string(), meta));
            }
        }
        if !outputs.is_empty() {
            println!();
            let path_width = outputs.iter().map(|(_, p, _)| p.len()).max().unwrap_or(0);
            for (name, path, meta) in outputs {
                println!(
                    "     {}  {:<path_width$}  {}",
                    style(format!("{name:<4}")).cyan().bold(),
                    path,
                    style(meta).dim()
                );
            }
        }
        println!();
    }
}
