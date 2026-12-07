//! Glue: read every sensor, group the processes, and write the verdict.

use std::ffi::CString;

use sysinfo::System;

use crate::group::build_groups;
use crate::model::{Host, Load, RawProc, Snapshot, Thermal};
use crate::{fans, procs, thermal, verdict};

/// Marketing-ish chip name straight from the kernel ("Apple M4 Max").
fn sysctl_string(name: &str) -> Option<String> {
    let cname = CString::new(name).ok()?;
    let mut size: libc::size_t = 0;
    // SAFETY: first call asks only for the length; the second fills a buffer of exactly that length.
    unsafe {
        if libc::sysctlbyname(
            cname.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
            || size == 0
        {
            return None;
        }
        let mut buffer = vec![0u8; size];
        if libc::sysctlbyname(
            cname.as_ptr(),
            buffer.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        ) != 0
        {
            return None;
        }
        buffer.truncate(size);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        String::from_utf8(buffer).ok()
    }
}

pub fn host() -> Host {
    Host {
        chip: sysctl_string("machdep.cpu.brand_string")
            .unwrap_or_else(|| "Unknown CPU".to_string()),
        os: format!(
            "macOS {}",
            System::os_version().unwrap_or_else(|_| "?".to_string())
        ),
        logical_cores: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
    }
}

fn matches_filter(group: &crate::model::Group, needle: &str) -> bool {
    let needle = needle.to_lowercase();
    group.label.to_lowercase().contains(&needle)
        || group
            .members
            .iter()
            .any(|m| m.name.to_lowercase().contains(&needle))
}

/// Which groups to look at. The verdict is about what you are looking at, so it follows the filter.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    /// Keep only groups whose name or members contain this text.
    pub include: Option<String>,
    /// Drop groups whose name or members contain any of these (handy for screenshots).
    pub hide: Vec<String>,
}

impl Filter {
    pub fn keeps(&self, group: &crate::model::Group) -> bool {
        self.include
            .as_deref()
            .is_none_or(|needle| matches_filter(group, needle))
            && !self.hide.iter().any(|needle| matches_filter(group, needle))
    }
}

/// Build a full snapshot from an already-sampled process list.
pub fn build(procs_list: &[RawProc], filter: &Filter) -> Snapshot {
    let host = host();
    // A monitor must not blame itself for the CPU it spends looking.
    let me = std::process::id();
    let observed: Vec<RawProc> = procs_list.iter().filter(|p| p.pid != me).cloned().collect();
    let mut groups = build_groups(&observed, procs::my_uid());
    let total_cpu: f32 = groups.iter().map(|g| g.cpu).sum();

    let pressure = thermal::pressure();
    let load = System::load_average()
        .map(|l| Load {
            one: l.one,
            five: l.five,
            fifteen: l.fifteen,
        })
        .unwrap_or(Load {
            one: 0.0,
            five: 0.0,
            fifteen: 0.0,
        });
    let thermal = Thermal {
        pressure,
        cpu_speed_limit_percent: thermal::cpu_speed_limit(),
        sensors: thermal::hottest_sensors(3),
        fans: fans::read_fans(),
    };

    groups.retain(|g| filter.keeps(g));

    let verdict_text = verdict::verdict(
        pressure,
        thermal.cpu_speed_limit_percent,
        total_cpu,
        host.logical_cores,
        &groups,
    );
    let tip = verdict::tip(pressure, total_cpu, host.logical_cores, &groups);

    Snapshot {
        version: env!("CARGO_PKG_VERSION"),
        host,
        thermal,
        load,
        total_cpu_percent: total_cpu,
        groups,
        verdict: verdict_text,
        tip,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc_(pid: u32, ppid: u32, exe: &str, cpu: f32) -> RawProc {
        RawProc {
            pid,
            ppid,
            name: exe.rsplit('/').next().unwrap().to_string(),
            exe: Some(exe.to_string()),
            cmd: vec![],
            cpu,
            rss: 0,
            uid: Some(procs::my_uid()),
            start_time: 0,
        }
    }

    #[test]
    fn heat_does_not_count_its_own_cpu() {
        let me = std::process::id();
        let list = vec![
            proc_(me, 1, "/usr/local/bin/heat", 500.0),
            proc_(me + 100_000, 1, "/usr/local/bin/other", 40.0),
        ];
        let snap = build(&list, &Filter::default());
        assert!(
            (snap.total_cpu_percent - 40.0).abs() < 0.01,
            "{}",
            snap.total_cpu_percent
        );
        assert!(snap.groups.iter().all(|g| g.root_pid != me));
    }

    #[test]
    fn filter_applies_to_the_verdict_too() {
        let list = vec![
            proc_(900_001, 1, "/usr/local/bin/alpha", 300.0),
            proc_(900_002, 1, "/usr/local/bin/beta", 200.0),
        ];
        let only_beta = Filter {
            include: Some("beta".into()),
            hide: vec![],
        };
        let snap = build(&list, &only_beta);
        assert_eq!(snap.groups.len(), 1);
        assert!(!snap.verdict.contains("alpha"), "{}", snap.verdict);
        let hide_alpha = Filter {
            include: None,
            hide: vec!["alpha".into()],
        };
        let snap = build(&list, &hide_alpha);
        assert!(snap.groups.iter().all(|g| g.label != "alpha"));
        assert!(!snap.verdict.contains("alpha"), "{}", snap.verdict);
    }
}
