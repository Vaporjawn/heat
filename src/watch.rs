//! `heat watch`: redraw the dashboard in place until Ctrl-C.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::render::{render_snapshot, Style, View};
use crate::{procs, snapshot};

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

const HISTORY: usize = 60;

pub fn run(
    interval: Duration,
    style: Style,
    top: usize,
    filter: &snapshot::Filter,
) -> Result<(), String> {
    if !std::io::stdout().is_terminal() {
        return Err("`heat watch` needs a terminal. Use `heat --json` for scripts.".to_string());
    }
    // SAFETY: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as usize);
        libc::signal(libc::SIGTERM, on_signal as *const () as usize);
    }

    let mut system = procs::primed_system();
    let mut trend: Vec<f32> = Vec::new();
    let mut stdout = std::io::stdout();
    // Hide the cursor and switch to the alternate screen so the scrollback stays clean.
    write!(stdout, "\x1b[?1049h\x1b[?25l").map_err(|e| e.to_string())?;

    while !STOP.load(Ordering::SeqCst) {
        let started = Instant::now();
        sleep(interval.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL));
        let processes = procs::resample(&mut system);
        let snap = snapshot::build(&processes, filter);
        trend.push(snap.total_cpu_percent);
        if trend.len() > HISTORY {
            trend.remove(0);
        }
        let frame = render_snapshot(
            &snap,
            &style,
            &View {
                top,
                trend: Some(&trend),
            },
        );
        let footer = style_footer(&style, started.elapsed());
        write!(stdout, "\x1b[H\x1b[J{frame}{footer}").map_err(|e| e.to_string())?;
        stdout.flush().map_err(|e| e.to_string())?;
    }

    write!(stdout, "\x1b[?25h\x1b[?1049l").map_err(|e| e.to_string())?;
    stdout.flush().map_err(|e| e.to_string())
}

fn style_footer(style: &Style, elapsed: Duration) -> String {
    let text = format!(
        "\n   refreshed in {} ms  ·  ctrl-c to quit\n",
        elapsed.as_millis()
    );
    if style.color {
        format!("\x1b[2m{text}\x1b[0m")
    } else {
        text
    }
}
