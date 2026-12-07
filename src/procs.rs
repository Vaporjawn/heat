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
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    sleep(window.max(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL));
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    collect(&system)
}

/// Take a second reading from an existing `System` (used by `watch`, which keeps one alive).
pub fn resample(system: &mut System) -> Vec<RawProc> {
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    collect(system)
}

fn collect(system: &System) -> Vec<RawProc> {
    system
        .processes()
        .iter()
        .map(|(pid, p)| RawProc {
            pid: pid.as_u32(),
            ppid: p.parent().map(|pp| pp.as_u32()).unwrap_or(0),
            name: p.name().to_string_lossy().into_owned(),
            exe: p.exe().map(|e| e.to_string_lossy().into_owned()),
            cmd: p
                .cmd()
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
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
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, refresh_kind());
    system
}

pub fn my_uid() -> u32 {
    // SAFETY: geteuid has no preconditions and cannot fail.
    unsafe { libc::geteuid() }
}
