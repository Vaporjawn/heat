//! Plain data types shared by every part of `heat`. They are all `Serialize`
//! so `heat --json` is simply the snapshot, serialized.

use serde::Serialize;

/// macOS thermal pressure, as published by the kernel (`com.apple.system.thermalpressurelevel`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pressure {
    Nominal,
    Fair,
    Serious,
    Critical,
    Unknown,
}

impl Pressure {
    /// Map the raw kernel level (0 nominal, 1 moderate, 2 heavy, 3 trapping, 4 sleeping).
    pub fn from_level(level: u64) -> Self {
        match level {
            0 => Pressure::Nominal,
            1 => Pressure::Fair,
            2 => Pressure::Serious,
            _ => Pressure::Critical,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Pressure::Nominal => "NOMINAL",
            Pressure::Fair => "FAIR",
            Pressure::Serious => "SERIOUS",
            Pressure::Critical => "CRITICAL",
            Pressure::Unknown => "UNKNOWN",
        }
    }

    /// Number of lit segments in the 4-segment gauge (0 for unknown).
    pub fn segments(self) -> usize {
        match self {
            Pressure::Nominal => 1,
            Pressure::Fair => 2,
            Pressure::Serious => 3,
            Pressure::Critical => 4,
            Pressure::Unknown => 0,
        }
    }

    /// True when macOS is already slowing the machine down (or is about to).
    pub fn is_hot(self) -> bool {
        matches!(
            self,
            Pressure::Fair | Pressure::Serious | Pressure::Critical
        )
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Sensor {
    pub label: String,
    pub celsius: f32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Fan {
    pub index: u8,
    pub rpm: f32,
    pub min_rpm: Option<f32>,
    pub max_rpm: Option<f32>,
}

impl Fan {
    /// Current speed as a 0..=100 percentage of the fan's own range, when known.
    pub fn percent(&self) -> Option<f32> {
        let (min, max) = (self.min_rpm?, self.max_rpm?);
        if max <= min {
            return None;
        }
        Some(((self.rpm - min) / (max - min) * 100.0).clamp(0.0, 100.0))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Thermal {
    pub pressure: Pressure,
    /// `CPU_Speed_Limit` from `pmset -g therm`; `None` when macOS has not limited the CPU.
    pub cpu_speed_limit_percent: Option<u8>,
    pub sensors: Vec<Sensor>,
    pub fans: Vec<Fan>,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Load {
    pub one: f64,
    pub five: f64,
    pub fifteen: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Host {
    pub chip: String,
    pub os: String,
    pub logical_cores: usize,
}

/// One OS process, trimmed to what grouping needs.
#[derive(Debug, Clone)]
pub struct RawProc {
    pub pid: u32,
    pub ppid: u32,
    pub name: String,
    pub exe: Option<String>,
    pub cmd: Vec<String>,
    /// Percent of one core (so 640.0 means six and a bit cores busy).
    pub cpu: f32,
    pub rss: u64,
    pub uid: Option<u32>,
    pub start_time: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupKind {
    /// A GUI application bundle (Chrome, VS Code, ...).
    App,
    /// A command-line job: a build, a script, a tool.
    Task,
    /// An Apple or root daemon (Spotlight, kernel_task, ...).
    System,
}

#[derive(Debug, Clone, Serialize)]
pub struct Member {
    pub name: String,
    pub count: usize,
    pub cpu: f32,
}

/// Everything started by one root process, summed up.
#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub label: String,
    pub kind: GroupKind,
    pub root_pid: u32,
    pub cpu: f32,
    pub rss_bytes: u64,
    pub process_count: usize,
    pub members: Vec<Member>,
    /// Why this group is hot, for the ones we recognise (Spotlight, kernel_task, ...).
    pub note: Option<String>,
    #[serde(skip)]
    pub pids: Vec<u32>,
    /// True when every process in the group belongs to the current user.
    pub owned: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Snapshot {
    pub version: &'static str,
    pub host: Host,
    pub thermal: Thermal,
    pub load: Load,
    pub total_cpu_percent: f32,
    pub groups: Vec<Group>,
    pub verdict: String,
    pub tip: Option<String>,
}
