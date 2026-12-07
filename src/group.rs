//! Turns a flat process list into "who started what" groups.
//!
//! The trick that makes `heat` useful: a hot build is never one process. `cargo`
//! spawns fourteen `rustc`s, each spawning a linker. Activity Monitor shows fifty
//! unrelated rows; `heat` walks parent pids up to the job's root (stopping at the
//! shell or terminal that launched it) and adds them up.

use std::collections::HashMap;

use crate::model::{Group, GroupKind, Member, RawProc};

/// Parents we never climb past: the group root is the child *below* one of these.
const BOUNDARIES: &[&str] = &[
    "launchd",
    "login",
    "sshd",
    "sshd-session",
    "tmux",
    "tmux: server",
    "screen",
    "zellij",
    // shells
    "zsh",
    "bash",
    "fish",
    "sh",
    "dash",
    "tcsh",
    "csh",
    "ksh",
    "nu",
    "pwsh",
    "xonsh",
    "elvish",
    // terminals
    "Terminal",
    "iTerm2",
    "Ghostty",
    "ghostty",
    "kitty",
    "alacritty",
    "Alacritty",
    "wezterm-gui",
    "WezTerm",
    "Warp",
    "Hyper",
    "Tabby",
    "rio",
    // agents that launch jobs through a shell
    "claude",
    "codex",
];

/// Processes `heat throttle` must never touch, whatever their owner.
pub const PROTECTED: &[&str] = &[
    "kernel_task",
    "launchd",
    "WindowServer",
    "loginwindow",
    "Finder",
    "Dock",
    "SystemUIServer",
    "coreaudiod",
    "hidd",
    "syslogd",
    "powerd",
    "configd",
    "cfprefsd",
    "distnoted",
    "notifyd",
    "UserEventAgent",
    "mds",
    "ControlCenter",
    "heat",
];

/// Daemons worth a plain-English name and a reason they run hot.
fn known_daemon(name: &str) -> Option<(&'static str, &'static str)> {
    let lower = name.to_ascii_lowercase();
    let table: &[(&str, &str, &str)] = &[
        ("mds", "Spotlight indexing", "Spotlight is re-indexing files, often after a big build or checkout writes thousands of files."),
        ("mdworker", "Spotlight indexing", "Spotlight is re-indexing files, often after a big build or checkout writes thousands of files."),
        ("mds_stores", "Spotlight indexing", "Spotlight is re-indexing files, often after a big build or checkout writes thousands of files."),
        ("kernel_task", "kernel_task (macOS cooling)", "kernel_task burns CPU on purpose to starve a hot chip; high usage here means macOS is already throttling."),
        ("fseventsd", "File system events (fseventsd)", "Something is writing a lot of files. Watch the build or sync that is touching the disk."),
        ("photoanalysisd", "Photos analysis", "Photos is scanning your library for faces and scenes. It finishes by itself, usually on power."),
        ("mediaanalysisd", "Photos analysis", "Photos is scanning your library for faces and scenes. It finishes by itself, usually on power."),
        ("backupd", "Time Machine backup", "A Time Machine backup is running."),
        ("softwareupdated", "Software Update", "macOS is downloading or preparing an update."),
        ("windowserver", "WindowServer (display)", "Drawing a lot: external displays, video, or an animated page."),
        ("trustd", "Certificate checks (trustd)", "Apps are validating a lot of signatures, often right after a rebuild."),
    ];
    table
        .iter()
        .find(|(prefix, _, _)| lower == *prefix || lower.starts_with(&format!("{prefix}_")))
        .map(|(_, label, note)| (*label, *note))
}

/// Last path component of `exe`, falling back to the kernel's (truncated) name.
pub fn display_name(p: &RawProc) -> String {
    if let Some(exe) = &p.exe {
        if let Some(file) = exe.rsplit('/').next() {
            if !file.is_empty() {
                return file.to_string();
            }
        }
    }
    p.name.clone()
}

/// `Some("Google Chrome")` for any process living inside `/Applications/Google Chrome.app/...`.
pub fn bundle_of(exe: &str) -> Option<String> {
    exe.split('/')
        .find(|part| part.ends_with(".app"))
        .map(|part| part.trim_end_matches(".app").to_string())
}

fn is_system_path(exe: &str) -> bool {
    !exe.starts_with("/usr/local/")
        && ["/System/", "/usr/", "/Library/Apple/", "/sbin/", "/bin/"]
            .iter()
            .any(|prefix| exe.starts_with(prefix))
}

/// "cargo build", "python3 mutate.py": the program plus up to two non-flag arguments.
pub fn describe(p: &RawProc) -> String {
    let program = display_name(p);
    let args: Vec<&str> = p
        .cmd
        .iter()
        .skip(1)
        .map(String::as_str)
        .filter(|a| !a.starts_with('-') && !a.is_empty())
        .take(2)
        .map(|a| a.rsplit('/').next().unwrap_or(a))
        .collect();
    if args.is_empty() {
        program
    } else {
        format!("{program} {}", args.join(" "))
    }
}

/// Climb from `start` to the job's root. Never loops, never panics on orphans.
fn root_of(start: u32, by_pid: &HashMap<u32, &RawProc>) -> u32 {
    let mut current = start;
    for _ in 0..64 {
        let Some(proc_) = by_pid.get(&current) else {
            return current;
        };
        if proc_.ppid <= 1 {
            return current;
        }
        match by_pid.get(&proc_.ppid) {
            None => return current,
            Some(parent) if BOUNDARIES.contains(&display_name(parent).as_str()) => return current,
            Some(_) => current = proc_.ppid,
        }
    }
    current
}

pub fn build_groups(procs: &[RawProc], my_uid: u32) -> Vec<Group> {
    let by_pid: HashMap<u32, &RawProc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut buckets: HashMap<String, Vec<&RawProc>> = HashMap::new();
    let mut roots: HashMap<String, u32> = HashMap::new();

    for p in procs {
        let root = root_of(p.pid, &by_pid);
        let root_proc = by_pid.get(&root).copied().unwrap_or(p);
        let key = match root_proc.exe.as_deref().and_then(bundle_of) {
            Some(bundle) => format!("app:{bundle}"),
            None => format!("pid:{root}"),
        };
        roots.entry(key.clone()).or_insert(root);
        buckets.entry(key).or_default().push(p);
    }

    let mut groups: Vec<Group> = buckets
        .into_iter()
        .map(|(key, members)| {
            let root_pid = roots[&key];
            let root_proc = by_pid.get(&root_pid).copied().unwrap_or(members[0]);
            let root_name = display_name(root_proc);
            let bundle = root_proc.exe.as_deref().and_then(bundle_of);
            // Root daemons hide their executable path from other users, so "can't see it,
            // and it isn't mine" is treated as a system service.
            let system = match root_proc.exe.as_deref() {
                Some(exe) => is_system_path(exe),
                None => root_proc.uid != Some(my_uid),
            };

            let known = known_daemon(&root_name)
                .or_else(|| members.iter().find_map(|m| known_daemon(&display_name(m))));
            let (label, note) = match (known, &bundle) {
                (Some((label, note)), _) => (label.to_string(), Some(note.to_string())),
                (None, Some(app)) => (app.clone(), None),
                (None, None) => (describe(root_proc), None),
            };
            let kind = if known.is_some() || (system && bundle.is_none()) {
                GroupKind::System
            } else if bundle.is_some() {
                GroupKind::App
            } else {
                GroupKind::Task
            };

            let mut per_name: HashMap<String, (usize, f32)> = HashMap::new();
            for m in &members {
                let entry = per_name.entry(display_name(m)).or_default();
                entry.0 += 1;
                entry.1 += m.cpu;
            }
            let mut member_list: Vec<Member> = per_name
                .into_iter()
                .map(|(name, (count, cpu))| Member { name, count, cpu })
                .collect();
            member_list.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(a.name.cmp(&b.name)));

            Group {
                label,
                kind,
                root_pid,
                cpu: members.iter().map(|m| m.cpu).sum(),
                rss_bytes: members.iter().map(|m| m.rss).sum(),
                process_count: members.len(),
                members: member_list,
                note,
                pids: members.iter().map(|m| m.pid).collect(),
                owned: members.iter().all(|m| m.uid == Some(my_uid)),
            }
        })
        .collect();

    groups.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(a.label.cmp(&b.label)));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc_(pid: u32, ppid: u32, exe: &str, cmd: &[&str], cpu: f32) -> RawProc {
        RawProc {
            pid,
            ppid,
            name: exe.rsplit('/').next().unwrap().to_string(),
            exe: Some(exe.to_string()),
            cmd: cmd.iter().map(|s| s.to_string()).collect(),
            cpu,
            rss: 1_000_000,
            uid: Some(501),
            start_time: 0,
        }
    }

    fn build_tree() -> Vec<RawProc> {
        vec![
            proc_(1, 0, "/sbin/launchd", &[], 0.5),
            proc_(100, 1, "/usr/bin/login", &[], 0.0),
            proc_(101, 100, "/bin/zsh", &["zsh"], 0.0),
            proc_(200, 101, "/Users/v/.cargo/bin/cargo", &["cargo", "build", "--release"], 5.0),
            proc_(201, 200, "/Users/v/.cargo/bin/rustc", &["rustc"], 180.0),
            proc_(202, 200, "/Users/v/.cargo/bin/rustc", &["rustc"], 170.0),
            proc_(203, 201, "/usr/bin/clang", &["clang"], 40.0),
            proc_(300, 1, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", &[], 10.0),
            proc_(301, 300, "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)", &[], 30.0),
            proc_(400, 1, "/System/Library/Frameworks/CoreServices.framework/Metadata.framework/Support/mds_stores", &[], 70.0),
        ]
    }

    #[test]
    fn build_children_are_summed_under_cargo_not_the_shell() {
        let groups = build_groups(&build_tree(), 501);
        let cargo = groups
            .iter()
            .find(|g| g.label == "cargo build")
            .expect("cargo group");
        assert_eq!(cargo.root_pid, 200);
        assert_eq!(cargo.process_count, 4);
        assert!((cargo.cpu - 395.0).abs() < 0.01);
        assert_eq!(cargo.kind, GroupKind::Task);
        assert_eq!(cargo.members[0].name, "rustc");
        assert_eq!(cargo.members[0].count, 2);
    }

    #[test]
    fn the_shell_itself_is_not_part_of_the_build() {
        let groups = build_groups(&build_tree(), 501);
        let cargo = groups.iter().find(|g| g.label == "cargo build").unwrap();
        assert!(!cargo.pids.contains(&101));
    }

    #[test]
    fn helpers_merge_into_their_app_bundle() {
        let groups = build_groups(&build_tree(), 501);
        let chrome = groups
            .iter()
            .find(|g| g.label == "Google Chrome")
            .expect("chrome");
        assert_eq!(chrome.kind, GroupKind::App);
        assert_eq!(chrome.process_count, 2);
        assert!((chrome.cpu - 40.0).abs() < 0.01);
    }

    #[test]
    fn spotlight_gets_a_name_and_a_reason() {
        let groups = build_groups(&build_tree(), 501);
        let mds = groups
            .iter()
            .find(|g| g.label == "Spotlight indexing")
            .expect("spotlight");
        assert_eq!(mds.kind, GroupKind::System);
        assert!(mds.note.as_deref().unwrap().contains("re-indexing"));
    }

    #[test]
    fn groups_are_sorted_hottest_first() {
        let groups = build_groups(&build_tree(), 501);
        assert!(groups.windows(2).all(|w| w[0].cpu >= w[1].cpu));
        assert_eq!(groups[0].label, "cargo build");
    }

    #[test]
    fn a_parent_cycle_does_not_hang() {
        let procs = vec![
            proc_(10, 11, "/usr/bin/a", &[], 1.0),
            proc_(11, 10, "/usr/bin/b", &[], 1.0),
        ];
        let groups = build_groups(&procs, 501);
        assert_eq!(groups.iter().map(|g| g.process_count).sum::<usize>(), 2);
    }

    #[test]
    fn orphans_with_missing_parents_are_their_own_group() {
        let procs = vec![proc_(50, 9999, "/usr/bin/orphan", &[], 3.0)];
        let groups = build_groups(&procs, 501);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].root_pid, 50);
    }

    #[test]
    fn describe_skips_flags_and_paths() {
        let p = proc_(
            1,
            0,
            "/usr/bin/python3",
            &["python3", "-I", "/tmp/x/mutate.py", "--fast"],
            1.0,
        );
        assert_eq!(describe(&p), "python3 mutate.py");
    }

    #[test]
    fn bundle_detection_uses_the_outermost_app() {
        let exe = "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper.app/Contents/MacOS/Code Helper";
        assert_eq!(bundle_of(exe).as_deref(), Some("Visual Studio Code"));
        assert_eq!(bundle_of("/usr/bin/true"), None);
    }

    #[test]
    fn ownership_requires_every_process_to_be_mine() {
        let mut procs = build_tree();
        procs[5].uid = Some(0);
        let groups = build_groups(&procs, 501);
        let cargo = groups.iter().find(|g| g.label == "cargo build").unwrap();
        assert!(!cargo.owned);
    }
}
