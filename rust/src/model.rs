use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

#[derive(Default)]
pub struct System {
    pub cpu_name: String,
    pub cpu: f64,
    pub cores: Vec<f64>,
    pub freq_mhz: u64,
    pub temp_c: Option<f64>,
    pub battery: Option<String>,
    pub load: [f64; 3],
    pub uptime: u64,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_cached: u64,
    pub mem_available: u64,
    pub mem_free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub disks: Vec<Disk>,
    pub networks: Vec<Network>,
}

#[derive(Default)]
pub struct Disk {
    pub mount: String,
    pub total: u64,
    pub used: u64,
    pub read_bps: u64,
    pub write_bps: u64,
    pub busy: Option<u64>,
}

#[derive(Default)]
pub struct Network {
    pub name: String,
    pub ip: String,
    pub rx: u64,
    pub tx: u64,
    pub down_bps: u64,
    pub up_bps: u64,
}

#[derive(Default)]
pub struct Gpu {
    pub name: String,
    pub utilization: Option<u32>,
    pub temp_c: Option<u32>,
    pub mem_used: u64,
    pub mem_total: u64,
    pub power_w: Option<f64>,
}

#[derive(Default, Clone)]
pub struct Process {
    pub pid: i32,
    pub ppid: i32,
    pub start: u64,
    pub name: String,
    pub command: Box<str>,
    pub user: Arc<str>,
    pub state: char,
    pub threads: u64,
    pub nice: i32,
    pub rss: u64,
    pub cpu: f64,
    pub cpu_history: CpuHistory,
    pub cumulative: f64,
    pub elapsed: u64,
    pub kernel: bool,
}

// Five braille cells hold ten whole-percent samples. Keep them inline rather
// than allocating a deque and a second identity map for every process.
#[derive(Clone, Copy, Default)]
pub struct CpuHistory {
    samples: [u8; 10],
    len: u8,
}

impl CpuHistory {
    pub fn push(&mut self, percent: f64) {
        self.samples.rotate_left(1);
        self.samples[9] = percent.round() as u8;
        self.len = (self.len + 1).min(10);
    }

    pub fn newest_first(&self) -> impl Iterator<Item = u64> + '_ {
        self.samples
            .iter()
            .rev()
            .take(self.len as usize)
            .map(|&v| u64::from(v))
    }
}

#[derive(Default, Debug, Clone, Copy, Eq, PartialEq)]
pub enum Sort {
    Pid,
    Program,
    Command,
    Threads,
    User,
    Memory,
    Cpu,
    #[default]
    Lazy,
}

impl Sort {
    pub const ALL: [Self; 8] = [
        Self::Pid,
        Self::Program,
        Self::Command,
        Self::Threads,
        Self::User,
        Self::Memory,
        Self::Cpu,
        Self::Lazy,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pid => "pid",
            Self::Program => "program",
            Self::Command => "arguments",
            Self::Threads => "threads",
            Self::User => "user",
            Self::Memory => "memory",
            Self::Cpu => "cpu direct",
            Self::Lazy => "cpu lazy",
        }
    }
}

#[derive(Default)]
pub struct ProcessRow {
    pub index: usize,
    pub depth: usize,
    pub has_children: bool,
    pub collapsed: bool,
    pub rss: u64,
    pub cpu: f64,
    pub threads: u64,
}

#[derive(Default)]
pub struct History {
    pub cpu: VecDeque<u64>,
    pub cores: Vec<VecDeque<u64>>,
    pub gpus: Vec<VecDeque<u64>>,
    pub temp: VecDeque<u64>,
    pub detail_mem: VecDeque<u64>,
    pub disk_busy: HashMap<String, VecDeque<u64>>,
    pub mem: VecDeque<u64>,
    pub available: VecDeque<u64>,
    pub free: VecDeque<u64>,
    pub cached: VecDeque<u64>,
    pub down: VecDeque<u64>,
    pub up: VecDeque<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Key(char),
    Sort(Sort),
    Row(usize),
    Detail,
    HideDetail,
    Left,
    Right,
    ClearFilter,
    Scroll(usize),
    Interval(bool),
}

#[derive(Default)]
pub struct Dashboard {
    pub system: System,
    pub gpus: Vec<Gpu>,
    pub processes: Vec<Process>,
    pub rows: Vec<ProcessRow>,
    pub history: History,
    pub network: usize,
    pub selected: usize,
    pub scroll: usize,
    pub page: usize,
    pub detail: Option<(i32, u64)>,
    pub query: String,
    pub editing: bool,
    pub filter_cursor: usize,
    pub sort: Sort,
    pub reverse: bool,
    pub tree: bool,
    pub per_core: bool,
    pub mem_bytes: bool,
    pub panels: [bool; 4],
    pub preset: Option<usize>,
    pub clock: String,
    pub cpu_bottom: bool,
    pub proc_left: bool,
    pub mem_below_net: bool,
    pub show_gpu: bool,
    pub show_disks: bool,
    pub io_mode: bool,
    pub net_auto: bool,
    pub net_sync: bool,
    pub net_zero: (u64, u64),
    pub interval: u64,
    pub paused: bool,
    pub low_color: bool,
    pub status: String,
    pub targets: Vec<(ratatui::layout::Rect, Action)>,
}
