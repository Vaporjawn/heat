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
            System::os_version().unwrap_or_else(|| "?".to_string())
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

/// Build a full snapshot from an already-sampled process list.
pub fn build(procs_list: &[RawProc], filter: Option<&str>) -> Snapshot {
    let host = host();
    let mut groups = build_groups(procs_list, procs::my_uid());
    let total_cpu: f32 = groups.iter().map(|g| g.cpu).sum();

    let pressure = thermal::pressure();
    let load_avg = System::load_average();
    let load = Load {
        one: load_avg.one,
        five: load_avg.five,
        fifteen: load_avg.fifteen,
    };
    let thermal = Thermal {
        pressure,
        cpu_speed_limit_percent: thermal::cpu_speed_limit(),
        sensors: thermal::hottest_sensors(3),
        fans: fans::read_fans(),
    };

    let verdict_text = verdict::verdict(
        pressure,
        thermal.cpu_speed_limit_percent,
        load.one,
        host.logical_cores,
        &groups,
    );
    let tip = verdict::tip(pressure, load.one, host.logical_cores, &groups);

    if let Some(needle) = filter {
        groups.retain(|g| matches_filter(g, needle));
    }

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
