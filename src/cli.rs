use clap::{Parser, Subcommand, ValueEnum};
use std::path::PathBuf;

#[derive(Debug, Parser)]
#[command(
    name = "workwrapped",
    version,
    about = "100% local, zero-cloud developer year-in-review: your laptop, coding agents, dev graveyard and hardware torture logs",
    long_about = "100% local, zero-cloud developer year-in-review.\n\n\
Just run `workwrapped`: it auto-discovers your sources, scans for a few seconds (hard cap ~8 s), writes \
./workwrapped-<year>.html and opens it. Use `workwrapped scan` for the full, unbounded scan."
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Commands>,

    /// Target wrapped year (default: the current year)
    #[arg(long, default_value_t = crate::model::current_year(), global = true)]
    pub year: i32,

    /// Root folders to scan for local git repositories (can be repeated)
    #[arg(long = "dev-root", global = true)]
    pub dev_roots: Vec<PathBuf>,

    /// Optional `.ics` calendar files or folders to scan for Meeting Survival stats
    #[arg(long = "ics", global = true)]
    pub ics_paths: Vec<PathBuf>,

    /// Optional explicit browser History/places.sqlite files or profile directories
    #[arg(long = "browser-path", global = true)]
    pub browser_paths: Vec<PathBuf>,

    /// Filter to specific acts (defaults to all 4 acts in parallel)
    #[arg(long = "act", value_enum, global = true)]
    pub acts: Vec<ActChoice>,

    /// Output path for the interactive Spotify-Wrapped-style HTML story deck
    #[arg(long = "html", short = 'o', global = true)]
    pub html_out: Option<PathBuf>,

    /// Emit machine-readable JSON to stdout instead of ANSI summary
    #[arg(long, global = true)]
    pub json: bool,

    /// Print ANSI summary to stdout (default when --json is not set)
    #[arg(long, global = true)]
    pub summary: bool,

    /// Anonymize/redact repo names, filenames, URLs, and meeting titles in output
    #[arg(long, global = true)]
    pub redact: bool,

    /// Disable ANSI colors in terminal summary
    #[arg(long, global = true)]
    pub no_color: bool,

    /// Open generated HTML report in the default browser
    #[arg(long, global = true)]
    pub open: bool,

    /// Never open the HTML deck (also: env WORKWRAPPED_NO_OPEN=1)
    #[arg(long, global = true, conflicts_with = "open")]
    pub no_open: bool,

    /// Time-boxed scan with auto-discovered sources (the default when no subcommand is given)
    #[arg(long, global = true)]
    pub quick: bool,

    /// Scan time budget in seconds (implies a time-boxed scan; quick default: 7)
    #[arg(long, global = true, value_name = "SECS")]
    pub budget: Option<f64>,

    /// Cover hook template, e.g. "You sent {prompts} prompts and said please {polite_prompts} times"
    /// (also: env WORKWRAPPED_HOOK). See `workwrapped hooks` for variables.
    #[arg(long, global = true, value_name = "TEMPLATE")]
    pub hook: Option<String>,
}

#[derive(Debug, Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum ActChoice {
    Laptop,
    Agents,
    Graveyard,
    Torture,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Full scan of your machine across all 4 acts (no time limit unless --quick/--budget)
    Scan,
    /// Generate a full synthetic Wrapped showcase across all 4 acts
    Demo,
    /// List the variables available to --hook templates (with demo values)
    Hooks,
}

impl Cli {
    /// `--hook`, else env `WORKWRAPPED_HOOK` (blank = none).
    pub fn hook_template(&self) -> Option<String> {
        self.hook
            .clone()
            .or_else(|| std::env::var("WORKWRAPPED_HOOK").ok())
            .filter(|h| !h.trim().is_empty())
    }

    /// `--no-open` or env `WORKWRAPPED_NO_OPEN` set to anything but "0"/"false".
    pub fn no_open(&self) -> bool {
        self.no_open
            || std::env::var("WORKWRAPPED_NO_OPEN").is_ok_and(|v| {
                let v = v.trim().to_ascii_lowercase();
                !v.is_empty() && v != "0" && v != "false"
            })
    }
}
