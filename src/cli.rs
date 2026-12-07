use clap::{Args, Parser, Subcommand};
use clap_complete::Shell;

#[derive(Parser, Debug)]
#[command(
    name = "heat",
    version,
    about = "Why is my Mac hot?",
    long_about = "Why is my Mac hot? Shows macOS thermal pressure, fan speed and temperatures, \
and the exact process tree causing the heat (cargo plus every rustc it spawned, Chrome plus every \
helper), then lets you push the worst offenders into the background with one command.",
    after_help = "Examples:\n  heat                    snapshot: thermals + who is making it hot\n  heat watch              live view, refreshes every 2 seconds\n  heat throttle           push busy command-line jobs to the background\n  heat throttle --dry-run see what would happen first\n  heat unthrottle         put everything back\n  heat line               one line for tmux / your prompt"
)]
pub struct Cli {
    /// Print machine-readable JSON instead of the dashboard.
    #[arg(long, global = true)]
    pub json: bool,

    /// Never use colour (also honoured: NO_COLOR).
    #[arg(long, global = true)]
    pub no_color: bool,

    /// How long to measure CPU, in milliseconds.
    #[arg(long, global = true, default_value_t = 1000, value_name = "MS")]
    pub sample: u64,

    /// How many groups to list.
    #[arg(short, long, global = true, default_value_t = 6, value_name = "N")]
    pub top: usize,

    /// Only show groups whose name or members contain TEXT.
    #[arg(short, long = "match", global = true, value_name = "TEXT")]
    pub filter: Option<String>,

    /// Hide groups whose name or members contain TEXT. Repeatable. Useful for screenshots.
    #[arg(long, global = true, value_name = "TEXT")]
    pub hide: Vec<String>,

    /// Exit with status 1 when thermal pressure is at least LEVEL (fair, serious, critical).
    #[arg(long, value_name = "LEVEL")]
    pub fail_at: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Live dashboard that refreshes in place. Ctrl-C to quit.
    Watch {
        /// Seconds between refreshes.
        #[arg(short, long, default_value_t = 2.0, value_name = "SECS")]
        interval: f64,
    },
    /// Push the busiest command-line jobs into the background scheduling class.
    Throttle(ThrottleArgs),
    /// Restore everything `heat throttle` changed.
    Unthrottle,
    /// One short line (pressure plus top culprit), for tmux or a shell prompt.
    Line,
    /// Print a shell completion script.
    Completions {
        #[arg(value_enum)]
        shell: Shell,
    },
}

#[derive(Args, Debug)]
pub struct ThrottleArgs {
    /// Show what would be throttled without changing anything.
    #[arg(long)]
    pub dry_run: bool,

    /// Ignore groups using less than this much CPU (100 = one full core).
    #[arg(long, default_value_t = 100.0, value_name = "PERCENT")]
    pub min_cpu: f32,

    /// Throttle exactly this pid and everything it started.
    #[arg(long, value_name = "PID")]
    pub pid: Option<u32>,

    /// Allow throttling GUI apps too (Chrome, editors). They may feel slower.
    #[arg(long)]
    pub include_apps: bool,

    /// Also raise the nice value. Cannot be undone without sudo.
    #[arg(long, value_name = "N")]
    pub nice: Option<i32>,
}
