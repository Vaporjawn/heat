//! Everything that turns a `Snapshot` into terminal text. Pure: it returns a
//! `String`, so tests can assert on the exact output with colour switched off.

use crate::model::{Fan, Group, GroupKind, Pressure, Snapshot};
use crate::throttle::{Outcome, Plan, Restored};

const WIDTH: usize = 74;

#[derive(Debug, Clone, Copy)]
pub struct Style {
    pub color: bool,
}

impl Style {
    fn paint(&self, codes: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{codes}m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }
    fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }
    fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }
    fn fg(&self, color256: u8, text: &str) -> String {
        self.paint(&format!("38;5;{color256}"), text)
    }
    fn fg_bold(&self, color256: u8, text: &str) -> String {
        self.paint(&format!("1;38;5;{color256}"), text)
    }
}

/// Green to red, left to right.
const GRADIENT: [u8; 8] = [34, 70, 148, 220, 214, 208, 202, 196];

fn heat_color(fraction: f32) -> u8 {
    let index = (fraction.clamp(0.0, 1.0) * (GRADIENT.len() - 1) as f32).round() as usize;
    GRADIENT[index]
}

fn pressure_color(pressure: Pressure) -> u8 {
    match pressure {
        Pressure::Nominal => 41,
        Pressure::Fair => 220,
        Pressure::Serious => 208,
        Pressure::Critical => 196,
        Pressure::Unknown => 244,
    }
}

fn visible_len(text: &str) -> usize {
    text.chars().count()
}

fn truncate(text: &str, max: usize) -> String {
    if visible_len(text) <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn pad_right(text: &str, width: usize) -> String {
    let len = visible_len(text);
    format!("{text}{}", " ".repeat(width.saturating_sub(len)))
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

/// A bar whose filled cells run green to red, so a long bar *looks* hot.
pub fn bar(style: &Style, fraction: f32, width: usize) -> String {
    let fraction = fraction.clamp(0.0, 1.0);
    let filled = ((fraction * width as f32).round() as usize).min(width);
    let mut out = String::new();
    for i in 0..width {
        if i < filled {
            out.push_str(&style.fg(heat_color((i + 1) as f32 / width as f32), "█"));
        } else {
            out.push_str(&style.dim("░"));
        }
    }
    out
}

/// `▁▂▃▅▇` history strip. `scale_max` is the value that fills a whole cell.
pub fn sparkline(values: &[f32], scale_max: f32, width: usize) -> String {
    const LEVELS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let start = values.len().saturating_sub(width);
    values[start..]
        .iter()
        .map(|v| {
            let f = if scale_max > 0.0 {
                (v / scale_max).clamp(0.0, 1.0)
            } else {
                0.0
            };
            LEVELS[((f * (LEVELS.len() - 1) as f32).round() as usize).min(LEVELS.len() - 1)]
        })
        .collect()
}

pub fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        if !current.is_empty() && visible_len(&current) + 1 + visible_len(word) > width {
            lines.push(std::mem::take(&mut current));
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(word);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn gauge(style: &Style, pressure: Pressure) -> String {
    let lit = pressure.segments();
    let color = pressure_color(pressure);
    let mut out = String::new();
    for i in 0..4 {
        if i < lit {
            out.push_str(&style.fg(color, "▰"));
        } else {
            out.push_str(&style.dim("▱"));
        }
    }
    out
}

fn fan_text(fan: &Fan) -> String {
    match fan.percent() {
        Some(p) => format!("{} rpm ({p:.0}%)", thousands(fan.rpm)),
        None => format!("{} rpm", thousands(fan.rpm)),
    }
}

fn label(style: &Style, name: &str) -> String {
    style.dim(&pad_right(name, 9))
}

fn member_summary(group: &Group, max_len: usize) -> String {
    let parts: Vec<String> = group
        .members
        .iter()
        .take(4)
        .map(|m| {
            if m.count > 1 {
                format!("{} ×{}", m.name, m.count)
            } else {
                m.name.clone()
            }
        })
        .collect();
    let mut text = parts.join(" · ");
    if group.members.len() > 4 {
        text.push_str(&format!(" · +{} more", group.members.len() - 4));
    }
    truncate(&text, max_len)
}

pub struct View<'a> {
    pub top: usize,
    pub trend: Option<&'a [f32]>,
}

pub fn render_snapshot(snapshot: &Snapshot, style: &Style, view: &View) -> String {
    let mut out = String::new();
    let t = &snapshot.thermal;
    let cores = snapshot.host.logical_cores;
    let rule = style.dim(&"─".repeat(WIDTH));

    out.push_str(&format!(
        " {}  {}\n",
        style.fg_bold(208, "heat"),
        style.dim(&format!(
            "{} · {} cores · {}",
            snapshot.host.chip, cores, snapshot.host.os
        ))
    ));
    out.push_str(&format!(" {rule}\n"));

    let color = pressure_color(t.pressure);
    let mut thermal_line = format!(
        " {}{}  {}",
        label(style, "THERMAL"),
        gauge(style, t.pressure),
        style.fg_bold(color, t.pressure.name())
    );
    match t.cpu_speed_limit_percent {
        Some(limit) => thermal_line.push_str(&format!(
            "   {}",
            style.fg_bold(196, &format!("CPU capped at {limit}%"))
        )),
        None => thermal_line.push_str(&format!("   {}", style.dim("CPU at full speed"))),
    }
    out.push_str(&thermal_line);
    out.push('\n');

    if !t.sensors.is_empty() {
        let sensors: Vec<String> = t
            .sensors
            .iter()
            .map(|s| {
                format!(
                    "{} {}",
                    s.label,
                    style.fg(
                        heat_color((s.celsius - 35.0) / 60.0),
                        &format!("{:.0}°C", s.celsius)
                    )
                )
            })
            .collect();
        out.push_str(&format!(
            " {}{}\n",
            label(style, "SENSORS"),
            sensors.join(&style.dim("  ·  "))
        ));
    }
    if !t.fans.is_empty() {
        let fans: Vec<String> = t
            .fans
            .iter()
            .map(|f| format!("fan {} {}", f.index, fan_text(f)))
            .collect();
        out.push_str(&format!(
            " {}{}\n",
            label(style, "FANS"),
            fans.join(&style.dim("  ·  "))
        ));
    }

    let busy = if cores == 0 {
        0.0
    } else {
        (snapshot.total_cpu_percent / (cores as f32 * 100.0)).clamp(0.0, 1.0)
    };
    out.push_str(&format!(
        " {}{}  {}\n",
        label(style, "CPU"),
        bar(style, busy, 20),
        style.fg(heat_color(busy), &format!("{:.0}% busy", busy * 100.0)),
    ));
    out.push_str(&format!(
        " {}{}\n",
        label(style, "LOAD AVG"),
        style.dim(&format!(
            "{:.1}  {:.1}  {:.1}",
            snapshot.load.one, snapshot.load.five, snapshot.load.fifteen
        )),
    ));
    if let Some(trend) = view.trend {
        out.push_str(&format!(
            " {}{}  {}\n",
            label(style, "TREND"),
            style.fg(208, &sparkline(trend, cores as f32 * 100.0, 40)),
            style.dim(&format!(
                "total CPU {}%",
                thousands(snapshot.total_cpu_percent)
            ))
        ));
    }

    out.push('\n');
    out.push_str(&format!(
        " {}{}{}\n",
        style.bold(&pad_right("WHO IS MAKING IT HOT", 43)),
        style.dim("CPU"),
        style.dim("  % OF MACHINE")
    ));

    if snapshot.groups.is_empty() {
        out.push_str(&format!("  {}\n", style.dim("nothing matches")));
    }
    for (index, group) in snapshot.groups.iter().take(view.top).enumerate() {
        let fraction = if cores == 0 {
            0.0
        } else {
            group.cpu / (cores as f32 * 100.0)
        };
        let kind = match group.kind {
            GroupKind::App => style.dim("app"),
            GroupKind::Task => style.fg(75, "job"),
            GroupKind::System => style.dim("mac"),
        };
        out.push_str(&format!(
            " {:>2}  {} {} {:>7}  {} {:>3.0}%\n",
            index + 1,
            style.bold(&pad_right(&truncate(&group.label, 30), 30)),
            kind,
            format!("{}%", thousands(group.cpu)),
            bar(style, fraction.min(1.0) * 1.0, 14),
            (fraction * 100.0).min(999.0),
        ));
        let detail = if group.process_count > 1 || group.note.is_none() {
            member_summary(group, WIDTH - 8)
        } else {
            String::new()
        };
        if group.process_count > 1 {
            out.push_str(&format!(
                "     {}\n",
                style.dim(&format!("{} processes: {}", group.process_count, detail))
            ));
        } else if let Some(note) = &group.note {
            out.push_str(&format!("     {}\n", style.dim(&truncate(note, WIDTH - 8))));
        }
    }
    let hidden_busy = snapshot
        .groups
        .iter()
        .skip(view.top)
        .filter(|g| g.cpu >= 1.0)
        .count();
    if hidden_busy > 0 {
        out.push_str(&format!(
            "     {}\n",
            style.dim(&format!(
                "+{hidden_busy} quieter groups (use --top {})",
                view.top + hidden_busy
            ))
        ));
    }

    out.push('\n');
    let verdict_lines = wrap(&snapshot.verdict, WIDTH - 4);
    for (i, line) in verdict_lines.iter().enumerate() {
        let marker = if i == 0 {
            style.fg_bold(color, "▸")
        } else {
            " ".to_string()
        };
        out.push_str(&format!(" {marker} {}\n", style.bold(line)));
    }
    if let Some(tip) = &snapshot.tip {
        for (i, line) in wrap(tip, WIDTH - 4).iter().enumerate() {
            let marker = if i == 0 {
                style.fg(75, "→")
            } else {
                " ".to_string()
            };
            out.push_str(&format!(" {marker} {}\n", style.dim(line)));
        }
    }
    out
}

pub fn render_plan(plan: &Plan, style: &Style, dry_run: bool) -> String {
    let mut out = String::new();
    if plan.targets.is_empty() {
        out.push_str(&format!(
            " {} {}\n",
            style.fg_bold(41, "✓"),
            "Nothing to throttle: no job of yours is busy enough."
        ));
    }
    for target in &plan.targets {
        let verb = if dry_run {
            "would throttle"
        } else {
            "throttle"
        };
        out.push_str(&format!(
            " {} {} {}  {}\n",
            style.fg_bold(208, "▾"),
            style.dim(verb),
            style.bold(&target.label),
            style.dim(&format!(
                "{}% CPU · {} process{}",
                thousands(target.cpu),
                target.pids.len(),
                if target.pids.len() == 1 { "" } else { "es" }
            ))
        ));
    }
    for skipped in &plan.skipped {
        out.push_str(&format!(
            " {} {}  {}\n",
            style.dim("·"),
            style.dim(&format!(
                "skip {} ({}% CPU)",
                skipped.label,
                thousands(skipped.cpu)
            )),
            style.dim(&format!("— {}", skipped.reason))
        ));
    }
    out
}

pub fn render_outcomes(outcomes: &[Outcome], style: &Style) -> String {
    let mut out = String::new();
    let applied: usize = outcomes.iter().map(|o| o.applied).sum();
    for outcome in outcomes {
        for (pid, errno) in &outcome.failed {
            out.push_str(&format!(
                " {} pid {pid}: {}\n",
                style.fg_bold(196, "✗"),
                std::io::Error::from_raw_os_error(*errno)
            ));
        }
    }
    if applied > 0 {
        out.push_str(&format!(
            "\n {} {} in the background class (efficiency cores, low priority, throttled disk).\n   Undo any time:  {}\n",
            style.fg_bold(41, "✓"),
            style.bold(&format!("{applied} process{}", if applied == 1 { "" } else { "es" })),
            style.bold("heat unthrottle")
        ));
    }
    if outcomes.iter().any(|o| o.nice_note) {
        out.push_str(&format!(
            "   {}\n",
            style.dim("--nice cannot be undone without sudo; it ends when the process does.")
        ));
    }
    out
}

pub fn render_restored(restored: &Restored, style: &Style) -> String {
    if restored.restored == 0 && restored.gone == 0 {
        return format!(" {} {}\n", style.fg_bold(41, "✓"), "Nothing was throttled.");
    }
    let mut out = format!(
        " {} Restored {} process{} to normal priority.",
        style.fg_bold(41, "✓"),
        restored.restored,
        if restored.restored == 1 { "" } else { "es" }
    );
    if restored.gone > 0 {
        out.push_str(&style.dim(&format!("  ({} had already exited.)", restored.gone)));
    }
    if restored.nice_stuck > 0 {
        out.push_str(&style.dim(&format!(
            "  {} keep a raised nice value until they exit.",
            restored.nice_stuck
        )));
    }
    out.push('\n');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Host, Load, Member, Sensor, Thermal};

    fn snapshot() -> Snapshot {
        Snapshot {
            version: "0.1.0",
            host: Host {
                chip: "Apple M4 Max".into(),
                os: "macOS 27.3".into(),
                logical_cores: 16,
            },
            thermal: Thermal {
                pressure: Pressure::Serious,
                cpu_speed_limit_percent: Some(75),
                sensors: vec![Sensor {
                    label: "PMU tdie3".into(),
                    celsius: 71.4,
                }],
                fans: vec![Fan {
                    index: 0,
                    rpm: 2310.0,
                    min_rpm: Some(1200.0),
                    max_rpm: Some(6000.0),
                }],
            },
            load: Load {
                one: 28.4,
                five: 17.9,
                fifteen: 10.2,
            },
            total_cpu_percent: 1240.0,
            groups: vec![
                Group {
                    label: "cargo build".into(),
                    kind: GroupKind::Task,
                    root_pid: 1,
                    cpu: 1240.0,
                    rss_bytes: 0,
                    process_count: 17,
                    members: vec![
                        Member {
                            name: "rustc".into(),
                            count: 14,
                            cpu: 1100.0,
                        },
                        Member {
                            name: "sccache".into(),
                            count: 2,
                            cpu: 40.0,
                        },
                    ],
                    note: None,
                    pids: vec![1],
                    owned: true,
                },
                Group {
                    label: "Spotlight indexing".into(),
                    kind: GroupKind::System,
                    root_pid: 2,
                    cpu: 90.0,
                    rss_bytes: 0,
                    process_count: 1,
                    members: vec![Member {
                        name: "mds_stores".into(),
                        count: 1,
                        cpu: 90.0,
                    }],
                    note: Some("Spotlight is re-indexing files.".into()),
                    pids: vec![2],
                    owned: false,
                },
            ],
            verdict: "Your Mac is running serious because cargo build is using 1,240% CPU.".into(),
            tip: Some("Run `heat throttle` to push cargo build to the background.".into()),
        }
    }

    fn plain() -> Style {
        Style { color: false }
    }

    #[test]
    fn snapshot_contains_every_section_without_colour() {
        let text = render_snapshot(
            &snapshot(),
            &plain(),
            &View {
                top: 6,
                trend: None,
            },
        );
        assert!(!text.contains('\x1b'), "no escape codes when colour is off");
        for needle in [
            "Apple M4 Max · 16 cores · macOS 27.3",
            "SERIOUS",
            "CPU capped at 75%",
            "PMU tdie3 71°C",
            "fan 0 2,310 rpm (23%)",
            "78% busy",
            "cargo build",
            "1,240%",
            "17 processes: rustc ×14 · sccache ×2",
            "Spotlight is re-indexing files.",
            "▸ Your Mac is running serious",
            "→ Run `heat throttle`",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
        }
    }

    #[test]
    fn colour_adds_escapes_and_nothing_else_changes_the_words() {
        let coloured = render_snapshot(
            &snapshot(),
            &Style { color: true },
            &View {
                top: 6,
                trend: None,
            },
        );
        assert!(coloured.contains("\x1b[38;5;208m"));
        let stripped = strip_ansi(&coloured);
        let plain_text = render_snapshot(
            &snapshot(),
            &plain(),
            &View {
                top: 6,
                trend: None,
            },
        );
        assert_eq!(stripped, plain_text);
    }

    fn strip_ansi(text: &str) -> String {
        let mut out = String::new();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for next in chars.by_ref() {
                    if next == 'm' {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn top_limits_rows_and_reports_the_rest() {
        let text = render_snapshot(
            &snapshot(),
            &plain(),
            &View {
                top: 1,
                trend: None,
            },
        );
        assert!(text.contains("+1 quieter groups"));
        assert!(!text.contains("Spotlight indexing"));
    }

    #[test]
    fn every_line_fits_the_width() {
        let text = render_snapshot(
            &snapshot(),
            &plain(),
            &View {
                top: 6,
                trend: Some(&[100.0, 400.0, 900.0]),
            },
        );
        for line in text.lines() {
            assert!(
                visible_len(line) <= WIDTH + 2,
                "line too wide ({}): {line}",
                visible_len(line)
            );
        }
    }

    #[test]
    fn bar_fills_proportionally() {
        let full = strip_ansi(&bar(&Style { color: true }, 1.0, 10));
        assert_eq!(full, "█".repeat(10));
        let half = bar(&plain(), 0.5, 10);
        assert_eq!(half, format!("{}{}", "█".repeat(5), "░".repeat(5)));
        assert_eq!(bar(&plain(), 7.0, 4), "████");
        assert_eq!(bar(&plain(), -1.0, 4), "░░░░");
    }

    #[test]
    fn sparkline_scales_and_clips() {
        assert_eq!(sparkline(&[0.0, 800.0, 1600.0], 1600.0, 10), "▁▅█");
        assert_eq!(sparkline(&[1.0, 2.0, 3.0, 4.0], 4.0, 2).chars().count(), 2);
        assert_eq!(sparkline(&[5.0], 0.0, 4), "▁");
    }

    #[test]
    fn wrap_breaks_on_words() {
        let lines = wrap("one two three four five", 9);
        assert_eq!(lines, vec!["one two", "three", "four five"]);
        assert!(wrap("", 10).is_empty());
    }

    #[test]
    fn truncate_adds_an_ellipsis() {
        assert_eq!(truncate("abcdef", 4), "abc…");
        assert_eq!(truncate("abc", 4), "abc");
    }

    #[test]
    fn restored_message_covers_each_case() {
        assert!(render_restored(&Restored::default(), &plain()).contains("Nothing was throttled"));
        let text = render_restored(
            &Restored {
                restored: 3,
                gone: 1,
                nice_stuck: 0,
            },
            &plain(),
        );
        assert!(text.contains("Restored 3 processes"));
        assert!(text.contains("1 had already exited"));
    }
}
