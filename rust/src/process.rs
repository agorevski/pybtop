use crate::model::{CpuHistory, Dashboard, Process, ProcessRow, Sort};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::sync::Arc;
use std::time::Instant;

#[cfg(target_os = "macos")]
use crate::macos as platform;
pub use platform::start_ticks;

/// Linux reads each process from procfs.
#[cfg(target_os = "linux")]
mod platform {
    use super::{parse_stat, stat_fields, sysconf, Process};
    use std::fs::{self, File};
    use std::io::Read;
    use std::os::unix::fs::MetadataExt;

    pub fn ticks_per_second() -> f64 {
        sysconf(libc::_SC_CLK_TCK, 100) as f64
    }

    pub fn uptime() -> f64 {
        fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_ascii_whitespace().next()?.parse::<f64>().ok())
            .unwrap_or_default()
    }

    pub fn start_ticks(pid: i32) -> Option<u64> {
        let bytes = fs::read(format!("/proc/{pid}/stat")).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let (_, mut fields) = stat_fields(&text)?;
        fields.nth(19)?.parse().ok()
    }

    /// Calls f(process, uid, cpu_ticks) for every readable /proc entry.
    pub fn each_process(mut f: impl FnMut(Process, u32, u64)) -> bool {
        let Ok(entries) = fs::read_dir("/proc") else {
            return false;
        };
        let page_size = sysconf(libc::_SC_PAGESIZE, 4096);
        let mut buf = Vec::with_capacity(4096);
        for entry in entries.flatten() {
            let Ok(pid) = entry.file_name().to_string_lossy().parse::<i32>() else {
                continue;
            };
            let mut path = entry.path().join("stat");
            buf.clear();
            if File::open(&path)
                .and_then(|mut f| f.read_to_end(&mut buf))
                .is_err()
            {
                continue;
            }
            let Some((mut p, ticks)) = parse_stat(pid, &String::from_utf8_lossy(&buf), page_size)
            else {
                continue;
            };
            let Ok(meta) = entry.metadata() else { continue };
            if !p.kernel {
                path.set_file_name("cmdline");
                buf.clear();
                if File::open(path)
                    .and_then(|f| f.take(64 * 1024).read_to_end(&mut buf))
                    .is_ok()
                {
                    let command = String::from_utf8_lossy(&buf);
                    p.command = super::printable(command.trim_end_matches('\0')).into_boxed_str();
                }
            }
            f(p, meta.uid(), ticks);
        }
        true
    }
}

#[derive(Default)]
pub struct ProcessSampler {
    previous: HashMap<(i32, u64), (u64, CpuHistory)>,
    last_sample: Option<Instant>,
}

pub fn printable(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\0' => ' ',
            '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => '?',
            c if c.is_control() => '?',
            c if c.is_whitespace() => ' ',
            _ => c,
        })
        .collect()
}

fn user_name(uid: u32) -> String {
    let mut record = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    let mut buf = [0u8; 16384];
    // getpwuid_r stores the name in buf; copy it before the buffer goes out of scope.
    unsafe {
        if libc::getpwuid_r(
            uid,
            record.as_mut_ptr(),
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut result,
        ) == 0
            && !result.is_null()
            && !(*result).pw_name.is_null()
        {
            return printable(&CStr::from_ptr((*result).pw_name).to_string_lossy());
        }
    }
    uid.to_string()
}

#[cfg(any(target_os = "linux", test))]
fn stat_fields(text: &str) -> Option<(&str, std::str::SplitAsciiWhitespace<'_>)> {
    // comm can itself contain spaces, newlines and closing parentheses.
    let (_, tail) = text.split_once('(')?;
    let (name, fields) = tail.rsplit_once(')')?;
    Some((name, fields.split_ascii_whitespace()))
}

#[cfg(any(target_os = "linux", test))]
fn parse_stat(pid: i32, text: &str, page_size: u64) -> Option<(Process, u64)> {
    const PF_KTHREAD: u64 = 0x0020_0000;
    let (name, mut fields) = stat_fields(text)?;
    let state = fields
        .next()?
        .chars()
        .next()
        .filter(char::is_ascii_alphabetic)?;
    let ppid = fields.next()?.parse().ok()?;
    let flags: u64 = fields.nth(4)?.parse().ok()?; // field 9
    let utime: u64 = fields.nth(4)?.parse().ok()?; // 14
    let stime = fields.next()?.parse().ok()?;
    let nice = fields.nth(3)?.parse().ok()?; // 19
    let threads = fields.next()?.parse().ok()?;
    let start = fields.nth(1)?.parse().ok()?; // 22
    let pages: u64 = fields.nth(1)?.parse().ok()?; // 24
    let process = Process {
        pid,
        ppid,
        name: printable(name),
        state,
        nice,
        threads,
        start,
        rss: pages.saturating_mul(page_size),
        kernel: flags & PF_KTHREAD != 0,
        ..Process::default()
    };
    Some((process, utime.saturating_add(stime)))
}

fn sysconf(key: libc::c_int, fallback: u64) -> u64 {
    let value = unsafe { libc::sysconf(key) };
    if value > 0 {
        value as u64
    } else {
        fallback
    }
}

fn update_usage(
    p: &mut Process,
    ticks: u64,
    previous: Option<u64>,
    capacity: f64,
    uptime: f64,
    hz: f64,
) {
    if let Some(previous) = previous {
        if capacity > 0.0 {
            p.cpu = (100.0 * ticks.saturating_sub(previous) as f64 / capacity).min(100.0);
        }
    }
    if uptime > 0.0 {
        let age_ticks = uptime * hz - p.start as f64;
        p.elapsed = (age_ticks / hz) as u64;
        p.cumulative = ticks as f64 / age_ticks.max(1.0);
    }
}

impl ProcessSampler {
    pub fn sample(&mut self) -> Vec<Process> {
        let now = Instant::now();
        let hz = platform::ticks_per_second();
        let cores = sysconf(libc::_SC_NPROCESSORS_ONLN, 1) as f64;
        let capacity = self
            .last_sample
            .map_or(0.0, |last| (now - last).as_secs_f64() * hz * cores);
        let uptime = platform::uptime();
        let mut users = HashMap::<u32, Arc<str>>::new();
        let mut current = HashMap::with_capacity(self.previous.len());
        let mut processes = Vec::with_capacity(self.previous.len());
        let listed = platform::each_process(|mut p, uid, ticks| {
            p.user = users
                .entry(uid)
                .or_insert_with(|| user_name(uid).into())
                .clone();
            let key = (p.pid, p.start);
            let previous = self.previous.get(&key);
            update_usage(
                &mut p,
                ticks,
                previous.map(|&(ticks, _)| ticks),
                capacity,
                uptime,
                hz,
            );
            if let Some(&(_, history)) = previous {
                p.cpu_history = history;
            }
            p.cpu_history.push(p.cpu);
            current.insert(key, (ticks, p.cpu_history));
            processes.push(p);
        });
        if !listed {
            return Vec::new();
        }
        self.previous = current;
        self.last_sample = Some(now);
        processes
    }
}

fn sort_indices(
    indices: &mut [usize],
    processes: &[Process],
    sort: Sort,
    reverse: bool,
    scale: f64,
) {
    match sort {
        Sort::Pid => indices.sort_unstable_by_key(|&i| processes[i].pid),
        Sort::Program => indices.sort_by_cached_key(|&i| processes[i].name.to_lowercase()),
        Sort::Command => indices.sort_by_cached_key(|&i| {
            let p = &processes[i];
            if p.command.is_empty() {
                p.name.as_str()
            } else {
                p.command.as_ref()
            }
            .to_lowercase()
        }),
        Sort::User => indices.sort_by_cached_key(|&i| processes[i].user.to_lowercase()),
        Sort::Threads => indices.sort_by_key(|&i| Reverse(processes[i].threads)),
        Sort::Memory => indices.sort_by_key(|&i| Reverse(processes[i].rss)),
        Sort::Cpu => indices.sort_by(|&a, &b| processes[b].cpu.total_cmp(&processes[a].cpu)),
        Sort::Lazy => {
            indices.sort_by(|&a, &b| processes[b].cumulative.total_cmp(&processes[a].cumulative))
        }
    }
    if reverse {
        indices.reverse();
    } else if sort == Sort::Lazy {
        // Keep lifetime ordering, promoting bursts relative to the top six processes.
        let mut peak: f64 = 10.0;
        let mut target = 30.0;
        let mut offset = 0;
        let mut moves = 0;
        for i in 0..indices.len() {
            let cpu = processes[indices[i]].cpu * scale;
            if i < 6 {
                peak = peak.max(cpu);
            } else if i == 6 {
                target = if peak > 30.0 { peak } else { 10.0 };
            }
            if i == offset && cpu > 30.0 {
                offset += 1;
            } else if cpu > target {
                indices[offset..=i].rotate_right(1);
                moves += 1;
                if moves == 10 {
                    break;
                }
            }
        }
    }
}

fn row(index: usize, p: &Process, scale: f64) -> ProcessRow {
    ProcessRow {
        index,
        rss: p.rss,
        threads: p.threads,
        cpu: p.cpu * scale,
        ..ProcessRow::default()
    }
}

fn tree_rows(d: &mut Dashboard, indices: &[usize], collapsed: &HashSet<i32>, scale: f64) {
    let processes = &d.processes;
    let visible: HashSet<_> = indices.iter().map(|&i| processes[i].pid).collect();
    let mut children: HashMap<i32, Vec<usize>> = HashMap::new();
    let mut roots = Vec::new();
    for &i in indices {
        let p = &processes[i];
        if p.ppid != p.pid && visible.contains(&p.ppid) {
            children.entry(p.ppid).or_default().push(i);
        } else {
            roots.push(i);
        }
    }

    // Walk iteratively; hidden descendants contribute to the outermost collapsed row.
    let mut stack = Vec::new();
    let mut seen = vec![false; processes.len()];
    for root in roots.into_iter().chain(indices.iter().copied()) {
        if seen[root] {
            continue;
        }
        stack.push((root, 0, None::<usize>));
        while let Some((i, depth, mut parent)) = stack.pop() {
            if seen[i] {
                continue;
            }
            seen[i] = true;
            let p = &processes[i];
            let kids = children.get(&p.pid);
            if let Some(target) = parent {
                let total = &mut d.rows[target];
                total.rss = total.rss.saturating_add(p.rss);
                total.threads = total.threads.saturating_add(p.threads);
                total.cpu += p.cpu * scale;
            } else {
                let mut r = row(i, p, scale);
                r.depth = depth;
                r.has_children = kids.is_some();
                r.collapsed = r.has_children && collapsed.contains(&p.pid);
                if r.collapsed {
                    parent = Some(d.rows.len());
                }
                d.rows.push(r);
            }
            if let Some(kids) = kids {
                stack.extend(kids.iter().rev().map(|&child| (child, depth + 1, parent)));
            }
        }
    }
    if d.reverse {
        d.rows.reverse();
    }
}

pub fn rebuild(d: &mut Dashboard, collapsed: &HashSet<i32>, hide_kernel: bool) {
    let query = d.query.to_lowercase();
    let numeric = query.bytes().all(|b| b.is_ascii_digit());
    let mut indices = Vec::with_capacity(d.processes.len());
    for (i, p) in d.processes.iter().enumerate() {
        if hide_kernel && p.kernel {
            continue;
        }
        if query.is_empty()
            || (numeric && p.pid.to_string().contains(&query))
            || p.name.to_lowercase().contains(&query)
            || p.user.to_lowercase().contains(&query)
            || p.command.to_lowercase().contains(&query)
        {
            indices.push(i);
        }
    }
    let scale = if d.per_core {
        d.system.cores.len().max(1) as f64
    } else {
        1.0
    };
    d.rows.clear();
    if d.tree {
        indices.sort_unstable_by_key(|&i| d.processes[i].pid);
        tree_rows(d, &indices, collapsed, scale);
    } else {
        sort_indices(&mut indices, &d.processes, d.sort, d.reverse, scale);
        d.rows
            .extend(indices.into_iter().map(|i| row(i, &d.processes[i], scale)));
    }
    d.selected = d.selected.min(d.rows.len().saturating_sub(1));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_handles_parentheses_controls_and_truncated_input() {
        let (p, ticks) = parse_stat(
            42,
            "42 ((sd-pam) x\n\x1b) S 1 0 0 0 -1 2097152 0 0 0 0 7 3 0 0 20 -5 4 0 99 0 1024",
            4096,
        )
        .unwrap();
        assert_eq!(p.name, "(sd-pam) x??");
        assert_eq!((p.ppid, p.state, p.nice, p.threads), (1, 'S', -5, 4));
        assert_eq!((ticks, p.start, p.rss), (10, 99, 4194304));
        assert!(p.kernel);
        assert!(parse_stat(1, "1 (init) S 0", 4096).is_none());
        assert_eq!(printable("sh\0-c\0\x1b[2J\x07\u{202e}"), "sh -c ?[2J??");
    }

    #[test]
    fn cpu_delta_uses_total_capacity_but_lifetime_uses_elapsed_ticks() {
        let mut p = Process {
            start: 100,
            ..Process::default()
        };
        update_usage(&mut p, 200, Some(100), 800.0, 5.0, 100.0);
        assert_eq!((p.cpu, p.cumulative, p.elapsed), (12.5, 0.5, 4));
        update_usage(&mut p, 50, Some(200), 800.0, 5.5, 100.0);
        assert_eq!(p.cpu, 0.0);
    }

    #[test]
    fn cpu_history_keeps_the_latest_five_braille_cells_in_display_order() {
        let mut history = CpuHistory::default();
        for value in 0..13 {
            history.push(value as f64);
        }
        assert!(history.newest_first().eq((3..13).rev()));
    }

    #[test]
    fn sampler_matches_live_start_ticks_and_resets_reused_pid() {
        let pid = std::process::id() as i32;
        let start = start_ticks(pid).unwrap();
        let mut sampler = ProcessSampler::default();
        let mut history = CpuHistory::default();
        history.push(90.0);
        sampler.previous.insert((pid, start + 1), (0, history));
        sampler.last_sample = Some(Instant::now());
        let p = sampler.sample().into_iter().find(|p| p.pid == pid).unwrap();
        assert_eq!(p.start, start);
        assert_eq!(p.cpu, 0.0);
        assert!(p.cpu_history.newest_first().eq([0]));
        assert!(!p.user.is_empty() && !p.kernel);
        assert!(!sampler.previous.contains_key(&(pid, start + 1)));
    }

    fn process(pid: i32, ppid: i32) -> Process {
        Process {
            pid,
            ppid,
            rss: 10,
            threads: 1,
            cpu: 2.0,
            ..Process::default()
        }
    }

    #[test]
    fn tree_aggregates_hidden_descendants_without_mutating_samples() {
        let mut d = Dashboard {
            processes: vec![process(3, 2), process(1, 0), process(4, 3), process(2, 1)],
            tree: true,
            per_core: true,
            selected: 3,
            ..Dashboard::default()
        };
        d.system.cores = vec![0.0; 4];
        rebuild(&mut d, &HashSet::from([2, 3]), false);
        assert_eq!((d.rows.len(), d.selected), (2, 1));
        let r = &d.rows[1];
        assert!(r.has_children && r.collapsed);
        assert_eq!(
            (r.index, r.depth, r.rss, r.threads, r.cpu),
            (3, 1, 30, 3, 24.0)
        );
        assert_eq!(d.processes[3].cpu, 2.0);
        d.query = "3".into();
        rebuild(&mut d, &HashSet::new(), false);
        assert_eq!((d.rows.len(), d.rows[0].depth, d.selected), (1, 0, 0));
    }

    #[test]
    fn lazy_promotes_bursts_unless_reversed_and_filter_hides_kernel_threads() {
        let mut d = Dashboard::default();
        for i in 1..=8 {
            let mut p = process(i, 0);
            p.cumulative = 1.0 / i as f64;
            p.user = "AnnSmith".into();
            p.kernel = i != 8;
            d.processes.push(p);
        }
        d.processes[7].cpu = 15.0;
        d.processes[6].cpu = 20.0;
        rebuild(&mut d, &HashSet::new(), false);
        assert_eq!(d.rows[0].index, 7);
        d.sort = Sort::Cpu;
        rebuild(&mut d, &HashSet::new(), false);
        assert_eq!(d.rows[0].index, 6);
        d.sort = Sort::Lazy;
        d.reverse = true;
        rebuild(&mut d, &HashSet::new(), false);
        assert_eq!((d.rows[0].index, d.rows[7].index), (7, 0));
        d.query = "nNsM".into();
        rebuild(&mut d, &HashSet::new(), true);
        assert_eq!((d.rows.len(), d.rows[0].index), (1, 7));
    }
}
