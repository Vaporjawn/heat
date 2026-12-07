//! Sample the process table twice, a window apart, so CPU numbers are real
//! (what each process used *during the window*), not lifetime averages like `ps`.

use std::thread::sleep;
use std::time::Duration;

use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

use crate::model::RawProc;

fn refresh_kind() -> ProcessRefreshKind {
    ProcessRefreshKind::nothing()
        .with_cpu()
        .with_memory()
        .with_cmd(UpdateKind::OnlyIfNotSet)
        .with_exe(UpdateKind::OnlyIfNotSet)
        .with_user(UpdateKind::OnlyIfNotSet)
}

pub fn sample(window: Duration) -> Vec<RawProc> {
    let mut system = primed_system();
    sleep(window.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL));
    resample(&mut system)
}

/// Take a second reading from an existing `System` (used by `watch`, which keeps one alive).
pub fn resample(system: &mut System) -> Vec<RawProc> {
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    collect(system)
}

/// Process names and arguments are chosen by whoever started the process, and `heat` prints
/// them to your terminal. Replace every control character (C0, DEL, C1 and the Unicode line
/// and paragraph separators), so a hostile `argv` cannot move the cursor, retitle the window
/// or inject keystrokes with an escape sequence.
pub fn sanitize(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() || c == '\u{2028}' || c == '\u{2029}' {
                '\u{fffd}'
            } else {
                c
            }
        })
        .collect()
}

fn collect(system: &System) -> Vec<RawProc> {
    system
        .processes()
        .iter()
        .map(|(pid, p)| RawProc {
            pid: pid.as_u32(),
            ppid: p.parent().map(|pp| pp.as_u32()).unwrap_or(0),
            name: sanitize(&p.name().to_string_lossy()),
            exe: p.exe().map(|e| sanitize(&e.to_string_lossy())),
            cmd: p
                .cmd()
                .iter()
                .map(|c| sanitize(&c.to_string_lossy()))
                .collect(),
            cpu: p.cpu_usage(),
            rss: p.memory(),
            uid: p.user_id().map(|u| **u),
            start_time: p.start_time(),
        })
        .collect()
}

/// A `System` primed with one process reading, ready for `resample`.
pub fn primed_system() -> System {
    let mut system = System::new().expect("sysinfo could not initialise on this Mac");
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    system
}

pub fn my_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}

#[cfg(test)]
mod tests {
    use super::sanitize;

    #[test]
    fn escape_sequences_and_other_control_characters_are_neutralised() {
        let hostile = "evil\x1b[2J\x1b]0;pwned\x07\u{9b}31m\r\n\x7f\u{2028}ok";
        let clean = sanitize(hostile);
        assert!(clean.chars().all(|c| !c.is_control()), "{clean:?}");
        assert!(clean.starts_with("evil") && clean.ends_with("ok"));
    }

    #[test]
    fn ordinary_names_are_untouched() {
        assert_eq!(
            sanitize("Code - Insiders Helper (Renderer) — ü 日本"),
            "Code - Insiders Helper (Renderer) — ü 日本"
        );
    }
}
