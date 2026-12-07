//! The one-sentence answer to "why is my Mac hot?". Pure functions, no I/O,
//! so every branch is unit-tested.

use crate::model::{Group, GroupKind, Pressure};

/// A group is only worth blaming when it keeps at least half a core busy.
const BLAME_THRESHOLD_CPU: f32 = 50.0;

fn share_of_machine(cpu: f32, cores: usize) -> f32 {
    if cores == 0 {
        return 0.0;
    }
    cpu / (cores as f32 * 100.0) * 100.0
}

fn thousands(value: f32) -> String {
    let digits = format!("{:.0}", value.max(0.0));
    let mut out = String::new();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn kind_phrase(group: &Group) -> &'static str {
    match group.kind {
        GroupKind::App => "an app",
        GroupKind::Task => "a command-line job",
        GroupKind::System => "a macOS service",
    }
}

/// The hottest group that is not `kernel_task` (which is a symptom, not a cause).
fn culprits(groups: &[Group]) -> Vec<&Group> {
    groups
        .iter()
        .filter(|g| !g.label.starts_with("kernel_task") && g.cpu >= BLAME_THRESHOLD_CPU)
        .collect()
}

pub fn verdict(
    pressure: Pressure,
    speed_limit: Option<u8>,
    total_cpu: f32,
    cores: usize,
    groups: &[Group],
) -> String {
    let blamed = culprits(groups);
    let busy_percent = share_of_machine(total_cpu, cores);
    let kernel_task_busy = groups
        .iter()
        .any(|g| g.label.starts_with("kernel_task") && g.cpu >= 100.0);

    let Some(top) = blamed.first() else {
        return match pressure {
            Pressure::Nominal => {
                "Cool and quiet. Nothing is keeping even half a core busy.".to_string()
            }
            Pressure::Unknown => {
                "No single job stands out, and macOS did not report a thermal level.".to_string()
            }
            hot => format!(
                "Thermal pressure is {}, but no single job stands out. Look at the room instead: \
                 direct sun, a blocked vent, a hot charger, or an external display.",
                hot.name().to_lowercase()
            ),
        };
    };

    let share = share_of_machine(top.cpu, cores);
    let mut out = if pressure.is_hot() {
        format!(
            "Your Mac is running {} because {} ({}) is using {}% CPU, {:.0}% of the whole machine, across {} process{}.",
            pressure.name().to_lowercase(),
            top.label,
            kind_phrase(top),
            thousands(top.cpu),
            share,
            top.process_count,
            if top.process_count == 1 { "" } else { "es" },
        )
    } else {
        format!(
            "Not hot. {} is the busiest thing at {}% CPU ({:.0}% of the machine), and the chip is comfortable.",
            top.label,
            thousands(top.cpu),
            share
        )
    };

    if let Some(second) = blamed.get(1) {
        if second.cpu >= 100.0 {
            out.push_str(&format!(
                " {} adds {}%.",
                second.label,
                thousands(second.cpu)
            ));
        }
    }
    if let Some(limit) = speed_limit {
        out.push_str(&format!(" macOS has already capped the CPU at {limit}%."));
    } else if kernel_task_busy && pressure.is_hot() {
        out.push_str(" kernel_task is busy because macOS is throttling to cool the chip.");
    }
    if !pressure.is_hot() && busy_percent >= 60.0 {
        out.push_str(&format!(
            " The machine is {busy_percent:.0}% busy, so it may warm up if this keeps going."
        ));
    }
    out
}

/// A concrete next step, only when `heat throttle` could actually help.
pub fn tip(pressure: Pressure, total_cpu: f32, cores: usize, groups: &[Group]) -> Option<String> {
    let overloaded = share_of_machine(total_cpu, cores) >= 60.0;
    if !pressure.is_hot() && !overloaded {
        return None;
    }
    let candidate = groups
        .iter()
        .find(|g| g.kind == GroupKind::Task && g.owned && g.cpu >= 100.0)?;
    Some(format!(
        "Run `heat throttle` to push {} to the background. Undo any time with `heat unthrottle`.",
        candidate.label
    ))
}

pub fn status_line(pressure: Pressure, groups: &[Group]) -> String {
    match culprits(groups).first() {
        Some(top) => format!(
            "{} · {} {}%",
            pressure.name(),
            top.label,
            thousands(top.cpu)
        ),
        None => pressure.name().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Member;

    fn group(label: &str, kind: GroupKind, cpu: f32, procs: usize) -> Group {
        Group {
            label: label.to_string(),
            kind,
            root_pid: 100,
            cpu,
            rss_bytes: 0,
            process_count: procs,
            members: vec![Member {
                name: "rustc".into(),
                count: procs,
                cpu,
            }],
            note: None,
            pids: vec![100],
            owned: true,
        }
    }

    #[test]
    fn cool_machine_says_so() {
        let v = verdict(
            Pressure::Nominal,
            None,
            1.0,
            16,
            &[group("Safari", GroupKind::App, 12.0, 3)],
        );
        assert!(v.starts_with("Cool and quiet"));
    }

    #[test]
    fn hot_machine_names_the_top_group_with_its_share() {
        let groups = [group("cargo build", GroupKind::Task, 640.0, 17)];
        let v = verdict(Pressure::Serious, None, 12.0, 16, &groups);
        assert!(
            v.contains("running serious because cargo build (a command-line job)"),
            "{v}"
        );
        assert!(v.contains("640% CPU"));
        assert!(v.contains("40% of the whole machine"));
        assert!(v.contains("17 processes"));
    }

    #[test]
    fn single_process_is_not_pluralised() {
        let v = verdict(
            Pressure::Fair,
            None,
            4.0,
            8,
            &[group("ffmpeg", GroupKind::Task, 300.0, 1)],
        );
        assert!(v.contains("1 process."), "{v}");
    }

    #[test]
    fn second_culprit_and_speed_limit_are_mentioned() {
        let groups = [
            group("cargo build", GroupKind::Task, 640.0, 9),
            group("Google Chrome", GroupKind::App, 210.0, 12),
        ];
        let v = verdict(Pressure::Critical, Some(70), 20.0, 16, &groups);
        assert!(v.contains("Google Chrome adds 210%"));
        assert!(v.contains("capped the CPU at 70%"));
    }

    #[test]
    fn kernel_task_is_a_symptom_not_a_culprit() {
        let groups = [
            group("kernel_task (macOS cooling)", GroupKind::System, 500.0, 1),
            group("ffmpeg", GroupKind::Task, 200.0, 1),
        ];
        let v = verdict(Pressure::Serious, None, 8.0, 16, &groups);
        assert!(v.contains("because ffmpeg"), "{v}");
        assert!(v.contains("kernel_task is busy because macOS is throttling"));
    }

    #[test]
    fn hot_with_no_culprit_points_at_the_room() {
        let v = verdict(
            Pressure::Serious,
            None,
            1.0,
            16,
            &[group("Safari", GroupKind::App, 10.0, 1)],
        );
        assert!(v.contains("direct sun"));
    }

    #[test]
    fn busy_but_cool_warns_when_the_machine_is_nearly_full() {
        let groups = [group("cargo build", GroupKind::Task, 1400.0, 6)];
        let v = verdict(Pressure::Nominal, None, 1400.0, 16, &groups);
        assert!(v.starts_with("Not hot."), "{v}");
        assert!(v.contains("88% busy"), "{v}");
    }

    #[test]
    fn a_big_load_average_alone_says_nothing() {
        // macOS load average counts blocked threads; only real CPU use matters here.
        let groups = [group("cargo build", GroupKind::Task, 300.0, 3)];
        let v = verdict(Pressure::Nominal, None, 300.0, 16, &groups);
        assert!(!v.contains("busy"), "{v}");
    }

    #[test]
    fn tip_only_appears_when_throttling_can_help() {
        let task = [group("cargo build", GroupKind::Task, 640.0, 9)];
        assert!(tip(Pressure::Serious, 4.0, 16, &task)
            .unwrap()
            .contains("heat throttle"));
        assert!(tip(Pressure::Nominal, 4.0, 16, &task).is_none());
        let app = [group("Google Chrome", GroupKind::App, 640.0, 9)];
        assert!(tip(Pressure::Serious, 4.0, 16, &app).is_none());
    }

    #[test]
    fn thousands_separators() {
        assert_eq!(thousands(640.0), "640");
        assert_eq!(thousands(1240.4), "1,240");
        assert_eq!(thousands(1_234_567.0), "1,234,567");
    }

    #[test]
    fn status_line_is_compact() {
        let groups = [group("cargo build", GroupKind::Task, 1240.0, 9)];
        assert_eq!(
            status_line(Pressure::Fair, &groups),
            "FAIR · cargo build 1,240%"
        );
        assert_eq!(status_line(Pressure::Nominal, &[]), "NOMINAL");
    }
}
