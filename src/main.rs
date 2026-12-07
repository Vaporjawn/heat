use std::io::IsTerminal;
use std::process::ExitCode;
use std::time::Duration;

use clap::{CommandFactory, Parser};

use heat_cli::cli::{Cli, Command, ThrottleArgs};
use heat_cli::model::Pressure;
use heat_cli::render::{
    render_outcomes, render_plan, render_restored, render_snapshot, Style, View,
};
use heat_cli::{procs, snapshot, throttle, verdict, watch};

fn color_enabled(no_color_flag: bool) -> bool {
    if no_color_flag || std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
        return false;
    }
    if std::env::var_os("CLICOLOR_FORCE").is_some_and(|v| v != "0") {
        return true;
    }
    std::io::stdout().is_terminal()
}

fn filter(cli: &Cli) -> snapshot::Filter {
    snapshot::Filter {
        include: cli.filter.clone(),
        hide: cli.hide.clone(),
    }
}

fn parse_level(text: &str) -> Result<Pressure, String> {
    match text.to_ascii_lowercase().as_str() {
        "fair" => Ok(Pressure::Fair),
        "serious" => Ok(Pressure::Serious),
        "critical" => Ok(Pressure::Critical),
        other => Err(format!(
            "unknown level '{other}' (use fair, serious or critical)"
        )),
    }
}

fn run_throttle(args: &ThrottleArgs, cli: &Cli, style: &Style) -> Result<(), String> {
    let processes = procs::sample(Duration::from_millis(cli.sample));
    let groups = heat_cli::group::build_groups(&processes, procs::my_uid());
    let options = throttle::Options {
        min_cpu: args.min_cpu,
        include_apps: args.include_apps,
        pid: args.pid,
        nice: args.nice,
    };
    let plan = throttle::plan(
        &groups,
        &processes,
        &options,
        std::process::id(),
        procs::my_uid(),
    );
    print!("{}", render_plan(&plan, style, args.dry_run));
    if args.dry_run || plan.targets.is_empty() {
        if args.dry_run && !plan.targets.is_empty() {
            println!("\n   Dry run: nothing was changed.");
        }
        return Ok(());
    }
    let path = throttle::state_path();
    let mut state = throttle::State::load(&path);
    let outcomes = throttle::apply(&plan, &options, &processes, &mut state);
    state
        .save(&path)
        .map_err(|e| format!("could not save undo state to {}: {e}", path.display()))?;
    print!("{}", render_outcomes(&outcomes, style));
    Ok(())
}

fn run_unthrottle(style: &Style) -> Result<(), String> {
    let path = throttle::state_path();
    let mut state = throttle::State::load(&path);
    let processes = procs::sample(Duration::from_millis(250));
    let restored = throttle::restore(&mut state, &processes);
    state
        .save(&path)
        .map_err(|e| format!("could not update undo state: {e}"))?;
    print!("{}", render_restored(&restored, style));
    Ok(())
}

fn run() -> Result<ExitCode, String> {
    let cli = Cli::parse();
    let style = Style {
        color: color_enabled(cli.no_color),
    };
    let fail_at = cli.fail_at.as_deref().map(parse_level).transpose()?;

    match &cli.command {
        Some(Command::Completions { shell }) => {
            clap_complete::generate(*shell, &mut Cli::command(), "heat", &mut std::io::stdout());
            return Ok(ExitCode::SUCCESS);
        }
        Some(Command::Watch { interval }) => {
            let interval = Duration::from_secs_f64(interval.clamp(0.2, 60.0));
            watch::run(interval, style, cli.top, &filter(&cli))?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Command::Throttle(args)) => {
            run_throttle(args, &cli, &style)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Command::Unthrottle) => {
            run_unthrottle(&style)?;
            return Ok(ExitCode::SUCCESS);
        }
        Some(Command::Line) | None => {}
    }

    let processes = procs::sample(Duration::from_millis(cli.sample));
    let snap = snapshot::build(&processes, &filter(&cli));

    if matches!(cli.command, Some(Command::Line)) {
        println!(
            "{}",
            verdict::status_line(snap.thermal.pressure, &snap.groups)
        );
    } else if cli.json {
        println!(
            "{}",
            serde_json::to_string_pretty(&snap).map_err(|e| e.to_string())?
        );
    } else {
        print!(
            "{}",
            render_snapshot(
                &snap,
                &style,
                &View {
                    top: cli.top,
                    trend: None
                }
            )
        );
    }

    match fail_at {
        Some(level)
            if snap.thermal.pressure >= level && snap.thermal.pressure != Pressure::Unknown =>
        {
            Ok(ExitCode::from(1))
        }
        _ => Ok(ExitCode::SUCCESS),
    }
}

fn main() -> ExitCode {
    // `heat | head` closes the pipe early; die quietly like every other Unix tool
    // instead of panicking inside `println!`.
    // SAFETY: resetting a signal disposition to its default before any threads exist.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    match run() {
        Ok(code) => code,
        Err(message) => {
            eprintln!("heat: {message}");
            ExitCode::from(2)
        }
    }
}
