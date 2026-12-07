//! Thermal readings that need no root: the kernel's thermal-pressure level,
//! `pmset`'s CPU speed limit, and the die/battery sensors sysinfo can see.

use std::ffi::{c_char, c_int, CString};
use std::process::Command;

use sysinfo::Components;

use crate::model::{Pressure, Sensor};

extern "C" {
    fn notify_register_check(name: *const c_char, out_token: *mut c_int) -> u32;
    fn notify_get_state(token: c_int, state: *mut u64) -> u32;
    fn notify_cancel(token: c_int) -> u32;
}

/// Raw kernel thermal level, or `None` if the notification is unavailable.
pub fn pressure_level() -> Option<u64> {
    let name = CString::new("com.apple.system.thermalpressurelevel").ok()?;
    let mut token: c_int = 0;
    let mut state: u64 = 0;
    // SAFETY: both out-pointers are valid for the duration of the calls, and the
    // token is cancelled before returning. These are plain libSystem functions.
    unsafe {
        if notify_register_check(name.as_ptr(), &mut token) != 0 {
            return None;
        }
        let status = notify_get_state(token, &mut state);
        notify_cancel(token);
        (status == 0).then_some(state)
    }
}

pub fn pressure() -> Pressure {
    pressure_level()
        .map(Pressure::from_level)
        .unwrap_or(Pressure::Unknown)
}

/// Pull `CPU_Speed_Limit` out of `pmset -g therm` output.
pub fn parse_speed_limit(pmset_output: &str) -> Option<u8> {
    pmset_output
        .lines()
        .find(|line| line.contains("CPU_Speed_Limit"))
        .and_then(|line| line.split('=').nth(1))
        .and_then(|value| value.trim().parse::<u8>().ok())
}

pub fn cpu_speed_limit() -> Option<u8> {
    let output = Command::new("pmset").args(["-g", "therm"]).output().ok()?;
    parse_speed_limit(&String::from_utf8_lossy(&output.stdout)).filter(|limit| *limit < 100)
}

/// The hottest distinct sensors, hottest first. Readings outside 1..130 C are noise.
pub fn hottest_sensors(limit: usize) -> Vec<Sensor> {
    let Ok(components) = Components::new_with_refreshed_list() else {
        return Vec::new();
    };
    let mut sensors: Vec<Sensor> = components
        .iter()
        .filter_map(|c| {
            let celsius = c.temperature()?;
            (celsius > 1.0 && celsius < 130.0).then(|| Sensor {
                label: c.label().to_string(),
                celsius,
            })
        })
        .collect();
    sensors.sort_by(|a, b| b.celsius.total_cmp(&a.celsius).then(a.label.cmp(&b.label)));
    sensors.dedup_by(|a, b| a.label == b.label);
    sensors.truncate(limit);
    sensors
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_limit_is_parsed_from_pmset() {
        let text = "Note: No thermal warning level has been recorded\nCPU_Scheduler_Limit \t= 100\nCPU_Available_CPUs \t= 16\nCPU_Speed_Limit \t= 70\n";
        assert_eq!(parse_speed_limit(text), Some(70));
    }

    #[test]
    fn missing_speed_limit_is_none() {
        assert_eq!(
            parse_speed_limit("Note: No CPU power status has been recorded\n"),
            None
        );
        assert_eq!(parse_speed_limit(""), None);
    }

    #[test]
    fn garbage_speed_limit_is_none() {
        assert_eq!(parse_speed_limit("CPU_Speed_Limit = fast"), None);
    }

    #[test]
    fn kernel_levels_map_to_named_pressure() {
        assert_eq!(Pressure::from_level(0), Pressure::Nominal);
        assert_eq!(Pressure::from_level(1), Pressure::Fair);
        assert_eq!(Pressure::from_level(2), Pressure::Serious);
        assert_eq!(Pressure::from_level(3), Pressure::Critical);
        assert_eq!(Pressure::from_level(4), Pressure::Critical);
    }

    #[test]
    fn the_live_kernel_answers() {
        // Any answer is fine; the point is that the FFI call does not fail on a real Mac.
        assert!(pressure_level().is_some());
    }
}
