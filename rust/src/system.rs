use crate::model::{Disk, Network, System};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::{CStr, CString};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Default)]
pub struct SystemSampler {
    cpu: BTreeMap<Option<u32>, CpuTime>,
    disks: HashMap<String, BlockIo>,
    networks: Counters,
    last: Option<Instant>,
}

impl SystemSampler {
    pub fn sample(&mut self) -> System {
        let mut system = System::default();
        self.cpu_usage(&read("/proc/stat"), &mut system);
        cpu_info(&read("/proc/cpuinfo"), &mut system);
        for (load, value) in system
            .load
            .iter_mut()
            .zip(read("/proc/loadavg").split_whitespace())
        {
            *load = value.parse().unwrap_or_default();
        }
        system.uptime = read("/proc/uptime")
            .split('.')
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or_default();
        system.temp_c = temperature();
        system.battery = battery();
        memory(
            &read("/proc/meminfo"),
            &read("/proc/spl/kstat/zfs/arcstats"),
            &mut system,
        );

        let now = Instant::now();
        let elapsed = self
            .last
            .replace(now)
            .map_or(0.0, |last| now.duration_since(last).as_secs_f64());
        system.disks = disks(&mut self.disks, elapsed);
        system.networks = networks(
            &read("/proc/net/dev"),
            &read("/proc/net/route"),
            addresses(),
            &mut self.networks,
            elapsed,
        );
        system
    }

    fn cpu_usage(&mut self, stat: &str, system: &mut System) {
        let previous = std::mem::take(&mut self.cpu);
        for line in stat.lines().take_while(|line| line.starts_with("cpu")) {
            if let Some((id, time)) = cpu_time(line) {
                self.cpu.insert(id, time);
            }
        }
        for (id, time) in &self.cpu {
            let percent = previous.get(id).map_or(0.0, |old| {
                let total = time.total.saturating_sub(old.total);
                let idle = time.idle.saturating_sub(old.idle);
                100.0 * total.saturating_sub(idle) as f64 / total.max(1) as f64
            });
            if id.is_none() {
                system.cpu = percent;
            } else {
                system.cores.push(percent);
            }
        }
    }
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read(path)
        .map(|data| {
            String::from_utf8(data)
                .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
        })
        .unwrap_or_default()
}

fn entries(dir: impl AsRef<Path>) -> Vec<PathBuf> {
    let mut paths: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort_unstable();
    paths
}

fn printable(text: &str) -> String {
    text.chars()
        .map(|ch| match ch {
            '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}' => '?',
            ch if ch.is_control() => '?',
            ch if ch.is_whitespace() => ' ',
            ch => ch,
        })
        .collect()
}

struct CpuTime {
    total: u64,
    idle: u64,
}

fn cpu_time(line: &str) -> Option<(Option<u32>, CpuTime)> {
    let mut fields = line.split_ascii_whitespace();
    let label = fields.next()?.strip_prefix("cpu")?;
    let id = if label.is_empty() {
        None
    } else {
        Some(label.parse().ok()?)
    };
    let mut time = CpuTime { total: 0, idle: 0 };
    // Guest ticks are already included in user and nice.
    for index in 0..8 {
        let ticks = match fields.next() {
            Some(field) => field.parse::<u64>().ok()?,
            None if index >= 4 => break,
            None => return None,
        };
        time.total = time.total.checked_add(ticks)?;
        if matches!(index, 3 | 4) {
            time.idle += ticks;
        }
    }
    Some((id, time))
}

fn cpu_info(info: &str, system: &mut System) {
    for (key, value) in info.lines().filter_map(|line| line.split_once(':')) {
        match key.trim() {
            "model name" | "Hardware" if system.cpu_name.is_empty() => {
                system.cpu_name = printable(value.trim());
            }
            "cpu MHz" => {
                let mhz = value.trim().parse::<f64>().unwrap_or_default();
                system.freq_mhz = system.freq_mhz.max(mhz.round() as u64);
            }
            _ => (),
        }
    }
    if system.freq_mhz == 0 {
        system.freq_mhz = entries("/sys/devices/system/cpu/cpufreq")
            .iter()
            .filter_map(|path| {
                read(path.join("scaling_cur_freq"))
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
            .max()
            .unwrap_or_default()
            / 1000;
    }
}

fn temperature() -> Option<f64> {
    let priority = [
        "coretemp",
        "k10temp",
        "zenpower",
        "cpu_thermal",
        "cpu-thermal",
        "acpitz",
    ];
    let mut chips: Vec<_> = entries("/sys/class/hwmon")
        .into_iter()
        .filter_map(|dir| {
            let name = read(dir.join("name"));
            let rank = priority.iter().position(|&s| s == name.trim())?;
            Some((rank, dir))
        })
        .collect();
    chips.sort_unstable();
    let celsius = |path: PathBuf| {
        read(path)
            .trim()
            .parse::<i64>()
            .ok()
            .map(|n| n as f64 / 1000.0)
    };
    for (_, dir) in chips {
        // Linux's coretemp, k10temp and zenpower expose package/Tctl on temp1.
        if let Some(temp) = celsius(dir.join("temp1_input")) {
            return Some(temp);
        }
        for path in entries(dir) {
            let name = path.file_name()?.to_string_lossy();
            if name.starts_with("temp") && name.ends_with("_input") {
                if let Some(temp) = celsius(path) {
                    return Some(temp);
                }
            }
        }
    }
    entries("/sys/class/thermal").iter().find_map(|dir| {
        let kind = read(dir.join("type"));
        match kind.trim() {
            "x86_pkg_temp" | "cpu-thermal" | "cpu_thermal" | "acpitz" => celsius(dir.join("temp")),
            _ => None,
        }
    })
}

fn battery() -> Option<String> {
    let mut ups = None;
    for dir in entries("/sys/class/power_supply") {
        let kind = read(dir.join("type"));
        if !matches!(kind.trim(), "Battery" | "UPS") || read(dir.join("present")).trim() == "0" {
            continue;
        }
        let number = |name: &str| read(dir.join(name)).trim().parse::<u64>().ok();
        let mut minutes = number("time_to_empty_now").map(|seconds| seconds / 60);
        let fraction = [
            ("energy_now", "energy_full", "power_now"),
            ("charge_now", "charge_full", "current_now"),
        ]
        .into_iter()
        .find_map(|(now, full, power)| {
            let now = number(now)?;
            let full = number(full).filter(|&n| n > 0)?;
            minutes = minutes.or_else(|| now.saturating_mul(60).checked_div(number(power)?));
            Some((100.0 * now as f64 / full as f64).round() as u64)
        });
        let Some(percent) = fraction.or_else(|| number("capacity")).map(|n| n.min(100)) else {
            continue;
        };
        let symbol = match read(dir.join("status")).trim() {
            "Charging" => '▲',
            "Discharging" => '▼',
            "Full" => '■',
            _ => match number("AC0/online").or_else(|| number("AC/online")) {
                Some(0) => '▼',
                Some(1) if percent == 100 => '■',
                Some(1) => '▲',
                _ => '○',
            },
        };
        let mut label = format!("BAT{symbol} {percent}%");
        if symbol == '▼' {
            if let Some(m) = minutes
                .or_else(|| number("time_to_empty"))
                .filter(|&m| m > 0)
            {
                label.push_str(&format!(" {:02}:{:02}", m / 60, m % 60));
            }
        }
        if kind.trim() == "Battery" {
            return Some(label);
        }
        ups.get_or_insert(label);
    }
    ups
}

fn memory(info: &str, arc: &str, system: &mut System) {
    let mut free = 0;
    let mut available = None;
    let mut swap_free = 0;
    for (key, value) in info.lines().filter_map(|line| line.split_once(':')) {
        let Some(kib) = value
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<u64>().ok())
        else {
            continue;
        };
        let bytes = kib.saturating_mul(1024);
        match key {
            "MemTotal" => system.mem_total = bytes,
            "MemFree" => free = bytes,
            "MemAvailable" => available = Some(bytes),
            "Cached" | "SReclaimable" => {
                system.mem_cached = system.mem_cached.saturating_add(bytes)
            }
            "SwapTotal" => system.swap_total = bytes,
            "SwapFree" => swap_free = bytes,
            _ => (),
        }
    }
    system.mem_free = free;
    system.mem_available = available.unwrap_or(free);
    let arc_value = |key: &str| {
        arc.lines().find_map(|line| {
            let mut fields = line.split_whitespace();
            if fields.next()? != key {
                return None;
            }
            fields.nth(1)?.parse::<u64>().ok()
        })
    };
    if let (Some(size), Some(min)) = (arc_value("size"), arc_value("c_min")) {
        system.mem_cached = system.mem_cached.saturating_add(size);
        system.mem_available = system
            .mem_available
            .saturating_add(size.saturating_sub(min));
    }
    system.mem_used = system.mem_total.saturating_sub(system.mem_available);
    system.swap_used = system.swap_total.saturating_sub(swap_free);
}

type Counters = HashMap<String, (u64, u64)>;

fn rates(now: (u64, u64), old: Option<&(u64, u64)>, elapsed: f64) -> (u64, u64) {
    let Some(&(a, b)) = old else { return (0, 0) };
    if elapsed <= 0.0 || now.0 < a || now.1 < b {
        return (0, 0);
    }
    (
        ((now.0 - a) as f64 / elapsed) as u64,
        ((now.1 - b) as f64 / elapsed) as u64,
    )
}

fn local_mount(line: &str) -> Option<(&str, String, &str)> {
    let (mount, device) = line.split_once(" - ")?;
    let mut fields = mount.split_ascii_whitespace();
    let id = fields.nth(2)?;
    let path = fields.nth(1)?;
    let mut fields = device.split_ascii_whitespace();
    let kind = fields.next()?;
    let source = fields.next()?;
    // Filter before statvfs: probing a stalled remote mount can block indefinitely.
    let local = match kind {
        "ext2" | "ext3" | "ext4" | "btrfs" | "xfs" | "vfat" | "exfat" | "ntfs" | "ntfs3"
        | "f2fs" | "jfs" | "reiserfs" | "bcachefs" | "iso9660" | "udf" | "hfsplus" => {
            source.starts_with("/dev/")
        }
        "zfs" => true,
        "overlay" => path == "/",
        _ => false,
    };
    if !local {
        return None;
    }
    let path = path
        .replace("\\040", " ")
        .replace("\\011", "\t")
        .replace("\\012", "\n")
        .replace("\\134", "\\");
    Some((id, path, source))
}

fn disk_space(path: &str) -> Option<(u64, u64)> {
    let path = CString::new(path).ok()?;
    let mut stats = std::mem::MaybeUninit::uninit();
    // statvfs initializes the entire output on success.
    let stats = unsafe {
        if libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
            return None;
        }
        stats.assume_init()
    };
    let blocks = stats.f_blocks as u64;
    let size = stats.f_frsize as u64;
    let total = blocks.saturating_mul(size);
    let used = blocks
        .saturating_sub(stats.f_bfree as u64)
        .saturating_mul(size);
    (total > 0).then_some((total, used))
}

#[derive(Debug, PartialEq)]
struct BlockIo {
    bytes: (u64, u64),
    busy_ms: u64,
}

fn block_io(stat: &str) -> Option<BlockIo> {
    let mut fields = stat.split_ascii_whitespace();
    // Linux block counters use 512-byte sectors, even on 4 KiB devices.
    let read = fields.nth(2)?.parse::<u64>().ok()?;
    let written = fields.nth(3)?.parse::<u64>().ok()?;
    let busy_ms = fields.nth(2)?.parse().ok()?;
    Some(BlockIo {
        bytes: (read.saturating_mul(512), written.saturating_mul(512)),
        busy_ms,
    })
}

fn disks(counters: &mut HashMap<String, BlockIo>, elapsed: f64) -> Vec<Disk> {
    let previous = std::mem::take(counters);
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let mounts = read("/proc/self/mountinfo");
    for (id, mount, source) in mounts.lines().filter_map(local_mount) {
        if seen.contains(source) {
            continue;
        }
        let Some((total, used)) = disk_space(&mount) else {
            continue;
        };
        seen.insert(source);
        let mut disk = Disk {
            mount: printable(&mount),
            total,
            used,
            ..Disk::default()
        };
        let io = block_io(&read(format!("/sys/dev/block/{id}/stat"))).or_else(|| {
            // Btrfs subvolumes can have anonymous device numbers in mountinfo.
            let name = source.strip_prefix("/dev/")?;
            if name.contains('/') {
                return None;
            }
            block_io(&read(format!("/sys/class/block/{name}/stat")))
        });
        if let Some(io) = io {
            let prev = previous.get(source);
            (disk.read_bps, disk.write_bps) = rates(io.bytes, prev.map(|v| &v.bytes), elapsed);
            disk.busy = Some(prev.filter(|_| elapsed > 0.0).map_or(0, |old| {
                let ms = io.busy_ms.saturating_sub(old.busy_ms);
                (ms as f64 / (elapsed * 10.0)).round().min(100.0) as u64
            }));
            counters.insert(source.to_owned(), io);
        }
        result.push(disk);
    }
    result.sort_by_key(|d| d.mount != "/");
    result
}

fn addresses() -> HashMap<String, IpAddr> {
    let mut ips = HashMap::new();
    let mut head = std::ptr::null_mut();
    // getifaddrs owns the linked list and its addresses until freeifaddrs.
    unsafe {
        if libc::getifaddrs(&mut head) != 0 {
            return ips;
        }
        let mut next = head;
        while let Some(interface) = next.as_ref() {
            next = interface.ifa_next;
            let addr = interface.ifa_addr;
            if addr.is_null() || interface.ifa_name.is_null() {
                continue;
            }
            let ip = match (*addr).sa_family as i32 {
                libc::AF_INET => {
                    let v4 = (*addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr;
                    IpAddr::V4(Ipv4Addr::from(v4.to_ne_bytes()))
                }
                libc::AF_INET6 => {
                    let v6 = (*addr.cast::<libc::sockaddr_in6>()).sin6_addr.s6_addr;
                    IpAddr::V6(Ipv6Addr::from(v6))
                }
                _ => continue,
            };
            let name = CStr::from_ptr(interface.ifa_name)
                .to_string_lossy()
                .into_owned();
            let value = ips.entry(name).or_insert(ip);
            if value.is_ipv6() && ip.is_ipv4() {
                *value = ip;
            }
        }
        libc::freeifaddrs(head);
    }
    ips
}

fn networks(
    dev: &str,
    routes: &str,
    ips: HashMap<String, IpAddr>,
    counters: &mut Counters,
    elapsed: f64,
) -> Vec<Network> {
    let default = routes.lines().find_map(|line| {
        let mut fields = line.split_ascii_whitespace();
        let name = fields.next()?;
        (fields.next()? == "00000000").then_some(name)
    });
    let previous = std::mem::take(counters);
    let mut result: Vec<_> = dev
        .lines()
        .filter_map(|line| {
            let (name, values) = line.rsplit_once(':')?;
            let name = name.trim();
            let mut values = values.split_ascii_whitespace();
            let rx = values.next()?.parse().ok()?;
            let tx = values.nth(7)?.parse().ok()?;
            let (down_bps, up_bps) = rates((rx, tx), previous.get(name), elapsed);
            counters.insert(name.to_owned(), (rx, tx));
            Some(Network {
                name: printable(name),
                ip: ips.get(name).map(ToString::to_string).unwrap_or_default(),
                rx,
                tx,
                down_bps,
                up_bps,
            })
        })
        .collect();
    let key = |name: &str| (Some(name) != default, name == "lo");
    result.sort_by(|a, b| key(&a.name).cmp(&key(&b.name)).then(a.name.cmp(&b.name)));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_deltas_ignore_guest_and_keep_hotplugged_cores_separate() {
        let mut sampler = SystemSampler::default();
        let mut first = System::default();
        sampler.cpu_usage("cpu 10 0 0 10 0\ncpu10 5 0 0 5\ncpu1 5 0 0 5", &mut first);
        assert_eq!(first.cores, [0.0, 0.0]);
        let mut next = System::default();
        sampler.cpu_usage(
            "cpu 15 0 0 12 3 0 0 0 4\ncpu10 10 0 0 5\ncpu2 80 0 0 30",
            &mut next,
        );
        assert_eq!(next.cpu, 50.0);
        assert_eq!(next.cores, [0.0, 100.0]);
    }

    #[test]
    fn memory_uses_available_and_only_reclaimable_arc() {
        let mut s = System::default();
        memory(
            "MemTotal: 20 kB\nMemFree: 1 kB\nMemAvailable: 5 kB\nCached: 3 kB\n\
             SReclaimable: 2 kB\nSwapTotal: 4 kB\nSwapFree: 1 kB",
            "size 4 4096\nc_min 4 1024",
            &mut s,
        );
        assert_eq!(s.mem_available, 8192);
        assert_eq!(s.mem_used, 12288);
        assert_eq!(s.mem_cached, 9216);
        assert_eq!(s.swap_used, 3072);
    }

    #[test]
    fn mounts_filter_remote_types_and_decode_before_display() {
        let mount = r"51 30 8:2 / /my\040disk\011 rw shared:1 - ext4 /dev/sda2 rw";
        let (id, path, _) = local_mount(mount).unwrap();
        assert_eq!(id, "8:2");
        assert_eq!(path, "/my disk\t");
        assert_eq!(printable(&path), "/my disk?");
        for kind in ["nfs", "cifs", "fuse.sshfs", "autofs", "tmpfs"] {
            assert!(local_mount(&mount.replace("ext4", kind)).is_none());
        }
        assert_eq!(
            block_io("17 1 20 2 14 3 12 4 0 6 7"),
            Some(BlockIo {
                bytes: (10240, 6144),
                busy_ms: 6
            })
        );
    }

    #[test]
    fn network_rates_follow_interface_not_position_and_reset() {
        let mut old = Counters::new();
        let sample =
            |dev, old: &mut Counters| networks(dev, "wlan0 00000000", HashMap::new(), old, 0.5);
        let first = sample(
            "eth0: 40 0 0 0 0 0 0 0 10\nwlan0: 10 0 0 0 0 0 0 0 20",
            &mut old,
        );
        assert_eq!(first[0].name, "wlan0");
        assert_eq!(first[0].down_bps, 0);
        let next = sample(
            "wlan0: 30 0 0 0 0 0 0 0 25\neth0: 2 0 0 0 0 0 0 0 3",
            &mut old,
        );
        assert_eq!((next[0].down_bps, next[0].up_bps), (40, 10));
        assert_eq!((next[1].down_bps, next[1].up_bps), (0, 0));
    }
}
