//! `heat throttle` / `heat unthrottle`.
//!
//! Throttling = moving a process into macOS's *background* scheduling class
//! (`PRIO_DARWIN_BG`, the same switch as `taskpolicy -b -p`). Background work runs
//! on the efficiency cores at low priority with throttled disk I/O, which is what
//! actually drops CPU heat. It is fully reversible by the owner, unlike `nice`,
//! which an unprivileged user can raise but never lower again. `--nice` is therefore
//! opt-in and says so.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::group::PROTECTED;
use crate::model::{Group, GroupKind, RawProc};

const PRIO_PROCESS: libc::c_int = 0;
const PRIO_DARWIN_PROCESS: libc::c_int = 4;
const PRIO_DARWIN_BG: libc::c_int = 0x1000;

#[derive(Debug, Clone)]
pub struct Options {
    /// Ignore groups using less than this many percent of one core.
    pub min_cpu: f32,
    pub include_apps: bool,
    /// Throttle exactly this pid and everything it started, regardless of CPU.
    pub pid: Option<u32>,
    /// Also set this nice value (cannot be undone without sudo).
    pub nice: Option<i32>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            min_cpu: 100.0,
            include_apps: false,
            pid: None,
            nice: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Target {
    pub label: String,
    pub cpu: f32,
    pub pids: Vec<u32>,
}

#[derive(Debug, Clone)]
pub struct Skipped {
    pub label: String,
    pub cpu: f32,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub targets: Vec<Target>,
    pub skipped: Vec<Skipped>,
}

/// `pid` plus every descendant, in the given process list.
pub fn subtree(root: u32, procs: &[RawProc]) -> Vec<u32> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for p in procs {
        children.entry(p.ppid).or_default().push(p.pid);
    }
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    let mut out = Vec::new();
    while let Some(pid) = stack.pop() {
        if !seen.insert(pid) {
            continue;
        }
        if procs.iter().any(|p| p.pid == pid) {
            out.push(pid);
        }
        if let Some(kids) = children.get(&pid) {
            stack.extend(kids);
        }
    }
    out.sort_unstable();
    out
}

/// Pids that must never be throttled: `heat` itself and the shell chain that launched it.
fn ancestry(me: u32, procs: &[RawProc]) -> HashSet<u32> {
    let by_pid: HashMap<u32, &RawProc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut out = HashSet::new();
    let mut current = me;
    for _ in 0..64 {
        if !out.insert(current) {
            break;
        }
        match by_pid.get(&current) {
            Some(p) if p.ppid > 0 => current = p.ppid,
            _ => break,
        }
    }
    out
}

fn is_protected(group: &Group) -> bool {
    group
        .members
        .iter()
        .any(|m| PROTECTED.contains(&m.name.as_str()))
}

pub fn plan(
    groups: &[Group],
    procs: &[RawProc],
    options: &Options,
    my_pid: u32,
    my_uid: u32,
) -> Plan {
    let mut plan = Plan::default();
    let never: HashSet<u32> = ancestry(my_pid, procs);
    let owned_pid: HashSet<u32> = procs
        .iter()
        .filter(|p| p.uid == Some(my_uid))
        .map(|p| p.pid)
        .collect();

    if let Some(root) = options.pid {
        let root_proc = procs.iter().find(|p| p.pid == root);
        let label = root_proc
            .map(crate::group::describe)
            .unwrap_or_else(|| format!("pid {root}"));
        let cpu: f32 = subtree(root, procs)
            .iter()
            .filter_map(|pid| procs.iter().find(|p| p.pid == *pid))
            .map(|p| p.cpu)
            .sum();
        let skip = |reason| Skipped {
            label: label.clone(),
            cpu,
            reason,
        };
        let protected =
            |p: &RawProc| root <= 1 || PROTECTED.contains(&crate::group::display_name(p).as_str());
        match root_proc {
            None => plan.skipped.push(skip("no such process")),
            Some(p) if p.pid <= 1 || protected(p) => {
                plan.skipped.push(skip("protected macOS process"))
            }
            Some(_) if !owned_pid.contains(&root) => plan
                .skipped
                .push(skip("owned by another user (needs sudo)")),
            Some(_) => {
                let pids: Vec<u32> = subtree(root, procs)
                    .into_iter()
                    .filter(|p| !never.contains(p) && owned_pid.contains(p))
                    .filter(|p| {
                        procs.iter().find(|q| q.pid == *p).is_some_and(|q| {
                            !PROTECTED.contains(&crate::group::display_name(q).as_str())
                        })
                    })
                    .collect();
                if pids.is_empty() {
                    plan.skipped
                        .push(skip("that is heat itself or the shell running it"));
                } else {
                    plan.targets.push(Target {
                        label: label.clone(),
                        cpu,
                        pids,
                    });
                }
            }
        }
        return plan;
    }

    for group in groups.iter().filter(|g| g.cpu >= options.min_cpu) {
        let skip = |reason| Skipped {
            label: group.label.clone(),
            cpu: group.cpu,
            reason,
        };
        if is_protected(group) {
            plan.skipped.push(skip("protected macOS process"));
        } else if group.kind == GroupKind::System {
            plan.skipped.push(skip("macOS service"));
        } else if group.kind == GroupKind::App && !options.include_apps {
            plan.skipped
                .push(skip("app you are using (add --include-apps)"));
        } else {
            let pids: Vec<u32> = group
                .pids
                .iter()
                .copied()
                .filter(|p| !never.contains(p) && owned_pid.contains(p))
                .collect();
            if pids.is_empty() {
                plan.skipped
                    .push(skip("owned by another user (needs sudo)"));
            } else {
                plan.targets.push(Target {
                    label: group.label.clone(),
                    cpu: group.cpu,
                    pids,
                });
            }
        }
    }
    plan
}

fn set_errno_zero() {
    // SAFETY: __error returns a valid thread-local errno pointer on macOS.
    unsafe { *libc::__error() = 0 };
}

fn last_errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

extern "C" {
    fn proc_pidinfo(
        pid: libc::c_int,
        flavor: libc::c_int,
        arg: u64,
        buffer: *mut libc::c_void,
        size: libc::c_int,
    ) -> libc::c_int;
}

const PROC_PIDTBSDINFO: libc::c_int = 3;
const PROC_BSDINFO_SIZE: usize = 136;
/// `pbi_flags` bits: the process put itself in the background / another process did.
const PROC_FLAG_DARWINBG: u32 = 0x8000;
const PROC_FLAG_EXT_DARWINBG: u32 = 0x10000;

/// Whether the kernel has the process in the Darwin background class.
///
/// `getpriority(PRIO_DARWIN_PROCESS)` cannot be trusted for this (it reads 0 even after a
/// successful `setpriority`, verified against a real process), so read the BSD process flags
/// from libproc instead.
pub fn is_background(pid: u32) -> Option<bool> {
    let mut buffer = [0u8; PROC_BSDINFO_SIZE];
    // SAFETY: the buffer is exactly the size libproc is told it has.
    let written = unsafe {
        proc_pidinfo(
            pid as libc::c_int,
            PROC_PIDTBSDINFO,
            0,
            buffer.as_mut_ptr().cast(),
            PROC_BSDINFO_SIZE as libc::c_int,
        )
    };
    if written != PROC_BSDINFO_SIZE as libc::c_int {
        return None;
    }
    let flags = u32::from_ne_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]);
    Some(flags & (PROC_FLAG_DARWINBG | PROC_FLAG_EXT_DARWINBG) != 0)
}

pub fn nice_of(pid: u32) -> Option<i32> {
    set_errno_zero();
    // SAFETY: plain syscall wrapper with integer arguments.
    let value = unsafe { libc::getpriority(PRIO_PROCESS, pid as libc::id_t) };
    (value != -1 || last_errno() == 0).then_some(value)
}

fn set_background(pid: u32, on: bool) -> Result<(), i32> {
    let value = if on { PRIO_DARWIN_BG } else { 0 };
    // SAFETY: plain syscall wrapper with integer arguments.
    if unsafe { libc::setpriority(PRIO_DARWIN_PROCESS, pid as libc::id_t, value) } == 0 {
        Ok(())
    } else {
        Err(last_errno())
    }
}

fn set_nice(pid: u32, nice: i32) -> Result<(), i32> {
    // SAFETY: plain syscall wrapper with integer arguments.
    if unsafe { libc::setpriority(PRIO_PROCESS, pid as libc::id_t, nice) } == 0 {
        Ok(())
    } else {
        Err(last_errno())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub pid: u32,
    pub start_time: u64,
    pub label: String,
    pub was_background: bool,
    pub original_nice: Option<i32>,
    pub nice_changed: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    pub entries: Vec<Entry>,
}

pub fn state_path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("heat").join("throttled.json")
}

impl State {
    pub fn load(path: &Path) -> State {
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        if self.entries.is_empty() {
            return match fs::remove_file(path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            };
        }
        let text = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        fs::write(path, text)
    }
}

#[derive(Debug, Clone)]
pub struct Outcome {
    pub label: String,
    pub applied: usize,
    pub failed: Vec<(u32, i32)>,
    pub nice_note: bool,
}

/// Apply a plan. `start_times` maps pid to start time so undo can detect pid reuse.
pub fn apply(plan: &Plan, options: &Options, procs: &[RawProc], state: &mut State) -> Vec<Outcome> {
    let start_of: HashMap<u32, u64> = procs.iter().map(|p| (p.pid, p.start_time)).collect();
    plan.targets
        .iter()
        .map(|target| {
            let mut outcome = Outcome {
                label: target.label.clone(),
                applied: 0,
                failed: Vec::new(),
                nice_note: false,
            };
            for &pid in &target.pids {
                let was_background = is_background(pid).unwrap_or(false);
                let original_nice = nice_of(pid);
                let mut nice_changed = false;
                match set_background(pid, true) {
                    Ok(()) => outcome.applied += 1,
                    Err(errno) => {
                        outcome.failed.push((pid, errno));
                        continue;
                    }
                }
                if let Some(nice) = options.nice {
                    nice_changed = set_nice(pid, nice).is_ok();
                    outcome.nice_note = true;
                }
                state.entries.retain(|e| e.pid != pid);
                state.entries.push(Entry {
                    pid,
                    start_time: start_of.get(&pid).copied().unwrap_or(0),
                    label: target.label.clone(),
                    was_background,
                    original_nice,
                    nice_changed,
                });
            }
            outcome
        })
        .collect()
}

#[derive(Debug, Default)]
pub struct Restored {
    pub restored: usize,
    pub gone: usize,
    pub nice_stuck: usize,
}

/// Undo everything recorded in `state`. Safe against pid reuse (start time must match).
pub fn restore(state: &mut State, procs: &[RawProc]) -> Restored {
    let live: HashMap<u32, u64> = procs.iter().map(|p| (p.pid, p.start_time)).collect();
    let mut result = Restored::default();
    for entry in state.entries.drain(..) {
        let alive = live
            .get(&entry.pid)
            .is_some_and(|&start| start == entry.start_time || entry.start_time == 0);
        if !alive {
            result.gone += 1;
            continue;
        }
        if !entry.was_background && set_background(entry.pid, false).is_ok() {
            result.restored += 1;
        }
        if entry.nice_changed {
            result.nice_stuck += 1;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group::build_groups;
    use std::process::{Command, Stdio};

    fn proc_(pid: u32, ppid: u32, exe: &str, cpu: f32, uid: u32) -> RawProc {
        RawProc {
            pid,
            ppid,
            name: exe.rsplit('/').next().unwrap().to_string(),
            exe: Some(exe.to_string()),
            cmd: vec![],
            cpu,
            rss: 0,
            uid: Some(uid),
            start_time: 1,
        }
    }

    fn tree() -> Vec<RawProc> {
        vec![
            proc_(1, 0, "/sbin/launchd", 0.0, 0),
            proc_(10, 1, "/bin/zsh", 0.0, 501),
            proc_(20, 10, "/usr/local/bin/heat", 0.0, 501),
            proc_(30, 10, "/Users/v/.cargo/bin/cargo", 5.0, 501),
            proc_(31, 30, "/Users/v/.cargo/bin/rustc", 300.0, 501),
            proc_(
                40,
                1,
                "/Applications/Slack.app/Contents/MacOS/Slack",
                150.0,
                501,
            ),
            proc_(50, 1, "/usr/sbin/mds_stores", 400.0, 0),
            proc_(60, 1, "/usr/local/bin/somebuild", 200.0, 0),
        ]
    }

    fn plan_for(options: Options) -> Plan {
        let procs = tree();
        let groups = build_groups(&procs, 501);
        plan(&groups, &procs, &options, 20, 501)
    }

    #[test]
    fn default_plan_targets_only_my_cli_jobs() {
        let p = plan_for(Options::default());
        assert_eq!(p.targets.len(), 1);
        assert_eq!(p.targets[0].label, "cargo");
        assert_eq!(p.targets[0].pids, vec![30, 31]);
    }

    #[test]
    fn apps_and_system_and_other_users_are_skipped_with_reasons() {
        let p = plan_for(Options::default());
        let reason = |label: &str| {
            p.skipped
                .iter()
                .find(|s| s.label == label)
                .map(|s| s.reason)
        };
        assert_eq!(
            reason("Slack").unwrap(),
            "app you are using (add --include-apps)"
        );
        assert!(reason("Spotlight indexing").is_some());
        assert_eq!(
            reason("somebuild").unwrap(),
            "owned by another user (needs sudo)"
        );
    }

    #[test]
    fn include_apps_adds_the_app() {
        let p = plan_for(Options {
            include_apps: true,
            ..Options::default()
        });
        assert!(p.targets.iter().any(|t| t.label == "Slack"));
    }

    #[test]
    fn min_cpu_filters_out_small_groups() {
        let p = plan_for(Options {
            min_cpu: 1000.0,
            ..Options::default()
        });
        assert!(p.targets.is_empty());
    }

    #[test]
    fn heat_and_its_shell_are_never_targets() {
        let procs = tree();
        let p = plan(
            &build_groups(&procs, 501),
            &procs,
            &Options {
                pid: Some(10),
                ..Options::default()
            },
            20,
            501,
        );
        let pids: Vec<u32> = p.targets.iter().flat_map(|t| t.pids.clone()).collect();
        assert!(!pids.contains(&10) && !pids.contains(&20));
        assert!(pids.contains(&30) && pids.contains(&31));
    }

    #[test]
    fn subtree_follows_children_only() {
        assert_eq!(subtree(30, &tree()), vec![30, 31]);
        assert_eq!(subtree(999, &tree()), Vec::<u32>::new());
    }

    #[test]
    fn state_round_trips_and_empty_state_removes_the_file() {
        let dir = std::env::temp_dir().join(format!("heat-state-test-{}", std::process::id()));
        let path = dir.join("throttled.json");
        let mut state = State::default();
        state.entries.push(Entry {
            pid: 7,
            start_time: 9,
            label: "x".into(),
            was_background: false,
            original_nice: Some(0),
            nice_changed: false,
        });
        state.save(&path).unwrap();
        assert_eq!(State::load(&path).entries.len(), 1);
        state.entries.clear();
        state.save(&path).unwrap();
        assert!(!path.exists());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_state_file_loads_as_empty() {
        let dir = std::env::temp_dir().join(format!("heat-corrupt-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("throttled.json");
        fs::write(&path, "{ not json").unwrap();
        assert!(State::load(&path).entries.is_empty());
        let _ = fs::remove_dir_all(dir);
    }

    /// Real syscalls on a real child process: throttle it, see the kernel flag flip, undo it.
    #[test]
    fn throttle_and_undo_a_real_process() {
        let mut child = Command::new("sleep")
            .arg("30")
            .stdout(Stdio::null())
            .spawn()
            .expect("spawn sleep");
        let pid = child.id();
        assert_eq!(
            is_background(pid),
            Some(false),
            "starts in the foreground class"
        );

        let live = vec![RawProc {
            start_time: 5,
            ..proc_(pid, 1, "/bin/sleep", 0.0, procs_uid())
        }];
        let plan = Plan {
            targets: vec![Target {
                label: "sleep".into(),
                cpu: 0.0,
                pids: vec![pid],
            }],
            skipped: vec![],
        };
        let mut state = State::default();
        let outcomes = apply(&plan, &Options::default(), &live, &mut state);
        assert_eq!(outcomes[0].applied, 1, "{:?}", outcomes[0].failed);
        assert_eq!(
            is_background(pid),
            Some(true),
            "kernel now reports the background class"
        );
        assert_eq!(state.entries.len(), 1);

        let restored = restore(&mut state, &live);
        assert_eq!(restored.restored, 1);
        assert_eq!(
            is_background(pid),
            Some(false),
            "undo returns it to the foreground class"
        );
        assert!(state.entries.is_empty());
        let _ = child.kill();
        let _ = child.wait();
    }

    fn procs_uid() -> u32 {
        crate::procs::my_uid()
    }

    #[test]
    fn restore_skips_a_reused_pid() {
        let mut state = State::default();
        state.entries.push(Entry {
            pid: 4242,
            start_time: 100,
            label: "old".into(),
            was_background: false,
            original_nice: Some(0),
            nice_changed: false,
        });
        let live = vec![RawProc {
            start_time: 200,
            ..proc_(4242, 1, "/bin/other", 0.0, 501)
        }];
        let restored = restore(&mut state, &live);
        assert_eq!(restored.gone, 1);
        assert_eq!(restored.restored, 0);
    }
}
