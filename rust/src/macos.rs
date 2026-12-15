//! macOS collectors. Everything here uses public libSystem interfaces (sysctl, Mach host
//! statistics, libproc and getfsstat), so no extra crates, frameworks or helper commands
//! are needed. Disk I/O rates, temperatures and battery state need IOKit and are not
//! collected; the UI already hides those readings when they are absent.

use crate::model::{Process, System};
use crate::process::printable;
use crate::system::{CpuTime, Mount};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::mem::{size_of, MaybeUninit};
use std::sync::OnceLock;

/// Process start times and CPU time are reported in microseconds.
const TICKS_PER_SECOND: f64 = 1_000_000.0;

pub fn ticks_per_second() -> f64 {
    TICKS_PER_SECOND
}
const COMMAND_LIMIT: usize = 64 * 1024;

fn sysctl_raw(mib: &[c_int], buf: &mut Vec<u8>) -> bool {
    let mut len = 0;
    // A null output pointer asks the kernel for the required size only.
    let sized = unsafe {
        libc::sysctl(
            mib.as_ptr().cast_mut(),
            mib.len() as u32,
            std::ptr::null_mut(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if sized != 0 {
        return false;
    }
    // Tables can grow between the two calls; leave headroom.
    len = len.saturating_add(len / 8).saturating_add(512);
    buf.clear();
    buf.resize(len, 0);
    let ok = unsafe {
        libc::sysctl(
            mib.as_ptr().cast_mut(),
            mib.len() as u32,
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    } == 0;
    buf.truncate(if ok { len.min(buf.len()) } else { 0 });
    ok
}

/// Reads a fixed-size sysctl value. Only used with plain-old-data types.
fn sysctl_value<T: Copy>(name: &str) -> Option<T> {
    let name = CString::new(name).ok()?;
    let mut value = MaybeUninit::<T>::zeroed();
    let mut len = size_of::<T>();
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    // A short write would leave part of T at its zeroed default; reject it.
    (status == 0 && len == size_of::<T>()).then(|| unsafe { value.assume_init() })
}

fn sysctl_string(name: &str) -> Option<String> {
    let name = CString::new(name).ok()?;
    let mut buf = [0u8; 256];
    let mut len = buf.len();
    let status = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            buf.as_mut_ptr().cast(),
            &mut len,
            std::ptr::null_mut(),
            0,
        )
    };
    if status != 0 {
        return None;
    }
    let text = CStr::from_bytes_until_nul(&buf[..len.min(buf.len())]).ok()?;
    Some(text.to_string_lossy().into_owned())
}

fn c_name(raw: &[c_char]) -> String {
    let bytes: Vec<u8> = raw
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

fn page_size() -> u64 {
    let value = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    if value > 0 {
        value as u64
    } else {
        4096
    }
}

/// Boot time in microseconds since the Unix epoch.
fn boot_micros() -> Option<u64> {
    static BOOT: OnceLock<Option<u64>> = OnceLock::new();
    *BOOT.get_or_init(|| {
        let boot = sysctl_value::<libc::timeval>("kern.boottime")?;
        let secs = u64::try_from(boot.tv_sec).ok()?;
        let usecs = u64::try_from(boot.tv_usec).ok()?;
        secs.checked_mul(1_000_000)?.checked_add(usecs)
    })
}

pub fn uptime() -> f64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64);
    boot_micros().map_or(0.0, |boot| {
        now.saturating_sub(boot) as f64 / TICKS_PER_SECOND
    })
}

// libc marks its Mach bindings deprecated in favour of the mach2 crate; the system calls
// themselves are stable, so use them here rather than adding a dependency.
#[allow(deprecated)]
pub fn cpu_times() -> Vec<(Option<u32>, CpuTime)> {
    let mut count: libc::natural_t = 0;
    let mut info: libc::processor_info_array_t = std::ptr::null_mut();
    let mut info_len: libc::mach_msg_type_number_t = 0;
    let status = unsafe {
        libc::host_processor_info(
            libc::mach_host_self(),
            libc::PROCESSOR_CPU_LOAD_INFO,
            &mut count,
            &mut info,
            &mut info_len,
        )
    };
    if status != libc::KERN_SUCCESS || info.is_null() {
        return Vec::new();
    }
    let states = libc::CPU_STATE_MAX as usize;
    let available = info_len as usize;
    let cores = (count as usize).min(available / states);
    // The kernel allocated info_len integers in our address space; copy before releasing them.
    let ticks: Vec<u64> = unsafe { std::slice::from_raw_parts(info, available) }
        .iter()
        .map(|&t| u64::from(t as u32))
        .collect();
    unsafe {
        libc::vm_deallocate(
            libc::mach_task_self(),
            info as libc::vm_address_t,
            available * size_of::<libc::integer_t>(),
        );
    }
    let mut total = CpuTime { total: 0, idle: 0 };
    let mut result = Vec::with_capacity(cores + 1);
    for (core, chunk) in ticks.chunks_exact(states).take(cores).enumerate() {
        let time = CpuTime {
            total: chunk.iter().sum(),
            idle: chunk[libc::CPU_STATE_IDLE as usize],
        };
        total.total = total.total.saturating_add(time.total);
        total.idle = total.idle.saturating_add(time.idle);
        result.push((Some(core as u32), time));
    }
    if !result.is_empty() {
        result.push((None, total));
    }
    result
}

pub fn fill(system: &mut System) {
    system.cpu_name = sysctl_string("machdep.cpu.brand_string")
        .map(|name| printable(name.trim()))
        .unwrap_or_default();
    // Intel Macs report a nominal frequency; Apple silicon does not expose one here.
    system.freq_mhz = sysctl_value::<u64>("hw.cpufrequency").unwrap_or_default() / 1_000_000;
    let mut load = [0.0f64; 3];
    if unsafe { libc::getloadavg(load.as_mut_ptr(), 3) } == 3 {
        system.load = load;
    }
    system.uptime = uptime() as u64;
    memory(system);
}

#[allow(deprecated)]
fn memory(system: &mut System) {
    system.mem_total = sysctl_value::<u64>("hw.memsize").unwrap_or_default();
    let mut stats = MaybeUninit::<libc::vm_statistics64>::zeroed();
    let mut count = libc::HOST_VM_INFO64_COUNT;
    let status = unsafe {
        libc::host_statistics64(
            libc::mach_host_self(),
            libc::HOST_VM_INFO64,
            stats.as_mut_ptr().cast(),
            &mut count,
        )
    };
    if status == libc::KERN_SUCCESS {
        // Fields the kernel did not fill stay zero.
        let vm = unsafe { stats.assume_init() };
        let page = page_size();
        let pages = |n: u32| u64::from(n).saturating_mul(page);
        // Matches Activity Monitor: app memory + wired + compressed.
        let app = vm.internal_page_count.saturating_sub(vm.purgeable_count);
        let used = pages(app)
            .saturating_add(pages(vm.wire_count))
            .saturating_add(pages(vm.compressor_page_count));
        system.mem_used = used.min(system.mem_total);
        system.mem_cached = pages(vm.external_page_count).saturating_add(pages(vm.purgeable_count));
        system.mem_free = pages(vm.free_count.saturating_sub(vm.speculative_count));
        system.mem_available = system.mem_total.saturating_sub(system.mem_used);
    }
    if let Some(swap) = sysctl_value::<libc::xsw_usage>("vm.swapusage") {
        system.swap_total = swap.xsu_total;
        system.swap_used = swap.xsu_used.min(swap.xsu_total);
    }
}

pub fn mounts() -> Vec<Mount> {
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    let capacity = count + 8;
    let mut stats: Vec<libc::statfs> = Vec::with_capacity(capacity);
    let Ok(bytes) = c_int::try_from(capacity * size_of::<libc::statfs>()) else {
        return Vec::new();
    };
    // MNT_NOWAIT returns cached figures, so a stalled network mount cannot block sampling.
    let filled = unsafe { libc::getfsstat(stats.as_mut_ptr(), bytes, libc::MNT_NOWAIT) };
    let Ok(filled) = usize::try_from(filled) else {
        return Vec::new();
    };
    unsafe { stats.set_len(filled.min(capacity)) };
    stats
        .iter()
        .filter_map(|fs| {
            let path = c_name(&fs.f_mntonname);
            let flags = fs.f_flags as c_int;
            let kind = c_name(&fs.f_fstypename);
            // System support volumes (VM, Preboot, Update, ...) are marked "don't browse".
            let shown = path == "/" || flags & libc::MNT_DONTBROWSE == 0;
            let local_kind = matches!(
                kind.as_str(),
                "apfs" | "hfs" | "msdos" | "exfat" | "ntfs" | "ufs" | "zfs" | "cd9660" | "udf"
            );
            if flags & libc::MNT_LOCAL == 0 || !shown || !local_kind {
                return None;
            }
            let size = u64::from(fs.f_bsize);
            let total = fs.f_blocks.saturating_mul(size);
            let used = fs.f_blocks.saturating_sub(fs.f_bfree).saturating_mul(size);
            (total > 0).then(|| Mount {
                source: c_name(&fs.f_mntfromname),
                path,
                total,
                used,
                io: None,
            })
        })
        .collect()
}

fn interface_name(index: u32) -> Option<String> {
    let mut buf = [0 as c_char; libc::IF_NAMESIZE];
    let name = unsafe { libc::if_indextoname(index, buf.as_mut_ptr()) };
    (!name.is_null()).then(|| c_name(&buf))
}

/// Iterates routing-socket messages, each starting with a u16 length.
fn messages(buf: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = buf;
    std::iter::from_fn(move || {
        let len = usize::from(u16::from_ne_bytes([*rest.first()?, *rest.get(1)?]));
        if len < 4 || len > rest.len() {
            return None;
        }
        let (message, tail) = rest.split_at(len);
        rest = tail;
        Some(message)
    })
}

pub fn net_counters() -> (Vec<(String, u64, u64)>, Option<String>) {
    let mut buf = Vec::new();
    let mut counters = Vec::new();
    let mib = [libc::CTL_NET, libc::PF_ROUTE, 0, 0, libc::NET_RT_IFLIST2, 0];
    if sysctl_raw(&mib, &mut buf) {
        for message in messages(&buf) {
            if message.len() < size_of::<libc::if_msghdr2>()
                || c_int::from(message[3]) != libc::RTM_IFINFO2
            {
                continue;
            }
            // The buffer is only byte-aligned; copy the header out.
            let header: libc::if_msghdr2 =
                unsafe { std::ptr::read_unaligned(message.as_ptr().cast()) };
            let data = header.ifm_data;
            if let Some(name) = interface_name(u32::from(header.ifm_index)) {
                counters.push((name, data.ifi_ibytes, data.ifi_obytes));
            }
        }
    }
    (counters, default_interface(&mut buf))
}

fn default_interface(buf: &mut Vec<u8>) -> Option<String> {
    let mib = [
        libc::CTL_NET,
        libc::PF_ROUTE,
        0,
        libc::AF_INET,
        libc::NET_RT_FLAGS,
        libc::RTF_GATEWAY,
    ];
    if !sysctl_raw(&mib, buf) {
        return None;
    }
    let header_len = size_of::<libc::rt_msghdr>();
    messages(buf).find_map(|message| {
        if message.len() < header_len {
            return None;
        }
        let header: libc::rt_msghdr = unsafe { std::ptr::read_unaligned(message.as_ptr().cast()) };
        if header.rtm_flags & libc::RTF_UP == 0 || header.rtm_addrs & libc::RTA_DST == 0 {
            return None;
        }
        // The destination is the first address after the header. The kernel may shorten an
        // all-zero sockaddr, so missing bytes read as zero.
        let addr = &message[header_len..];
        let len = usize::from(*addr.first()?).min(16).min(addr.len());
        let mut sockaddr = [0u8; 16];
        sockaddr[..len].copy_from_slice(&addr[..len]);
        (sockaddr[4..8] == [0; 4])
            .then(|| interface_name(u32::from(header.rtm_index)))
            .flatten()
    })
}

#[allow(deprecated)]
fn timebase() -> (u64, u64) {
    static BASE: OnceLock<(u64, u64)> = OnceLock::new();
    *BASE.get_or_init(|| {
        let mut info = libc::mach_timebase_info { numer: 0, denom: 0 };
        if unsafe { libc::mach_timebase_info(&mut info) } == 0 && info.numer > 0 && info.denom > 0 {
            (u64::from(info.numer), u64::from(info.denom))
        } else {
            (1, 1)
        }
    })
}

fn pid_info<T>(pid: i32, flavor: c_int) -> Option<T> {
    let mut value = MaybeUninit::<T>::zeroed();
    let size = c_int::try_from(size_of::<T>()).ok()?;
    let written = unsafe { libc::proc_pidinfo(pid, flavor, 0, value.as_mut_ptr().cast(), size) };
    // Partial results would leave fields at zero; only accept a complete record.
    (written == size).then(|| unsafe { value.assume_init() })
}

fn start_micros(bsd: &libc::proc_bsdinfo) -> u64 {
    let started = bsd
        .pbi_start_tvsec
        .saturating_mul(1_000_000)
        .saturating_add(bsd.pbi_start_tvusec);
    started.saturating_sub(boot_micros().unwrap_or_default())
}

pub fn start_ticks(pid: i32) -> Option<u64> {
    if pid < 0 {
        return None;
    }
    pid_info::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO).map(|bsd| start_micros(&bsd))
}

fn pids() -> Vec<i32> {
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    let mut pids = vec![0i32; count + 64];
    let Ok(bytes) = c_int::try_from(pids.len() * size_of::<i32>()) else {
        return Vec::new();
    };
    let filled = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
    pids.truncate(usize::try_from(filled).unwrap_or_default());
    pids
}

/// Arguments from KERN_PROCARGS2: argc, the executable path, padding, then argv.
/// Only readable for the caller's own processes unless running as root.
fn arguments(pid: i32, buf: &mut Vec<u8>) -> Option<String> {
    if !sysctl_raw(&[libc::CTL_KERN, libc::KERN_PROCARGS2, pid], buf) {
        return None;
    }
    let argc = usize::try_from(i32::from_ne_bytes(buf.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &buf[4..];
    let path_end = rest.iter().position(|&b| b == 0)?;
    let args_start = path_end + rest[path_end..].iter().position(|&b| b != 0)?;
    let mut command = Vec::new();
    for arg in rest[args_start..].split(|&b| b == 0).take(argc.min(4096)) {
        if !command.is_empty() {
            command.push(b' ');
        }
        command.extend_from_slice(arg);
        if command.len() >= COMMAND_LIMIT {
            command.truncate(COMMAND_LIMIT);
            break;
        }
    }
    Some(String::from_utf8_lossy(&command).into_owned())
}

fn executable(pid: i32) -> Option<String> {
    let mut buf = [0u8; 4 * libc::MAXPATHLEN as usize];
    let len = unsafe { libc::proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    let len = usize::try_from(len).ok().filter(|&n| n > 0)?;
    Some(String::from_utf8_lossy(&buf[..len.min(buf.len())]).into_owned())
}

/// Calls f(process, uid, cpu_ticks) for every process the caller can see. Processes owned by
/// other users still appear, but without CPU time, memory or thread counts unless running as root.
pub fn each_process(mut f: impl FnMut(Process, u32, u64)) -> bool {
    let pids = pids();
    if pids.is_empty() {
        return false;
    }
    let (numer, denom) = timebase();
    let mut args = Vec::new();
    for pid in pids {
        let Some(bsd) = pid_info::<libc::proc_bsdinfo>(pid, libc::PROC_PIDTBSDINFO) else {
            continue;
        };
        let task = pid_info::<libc::proc_taskinfo>(pid, libc::PROC_PIDTASKINFO);
        let name = Some(c_name(&bsd.pbi_name))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| c_name(&bsd.pbi_comm));
        let state = match bsd.pbi_status {
            libc::SIDL => 'I',
            libc::SRUN if task.as_ref().is_some_and(|t| t.pti_numrunning > 0) => 'R',
            libc::SRUN | libc::SSLEEP => 'S',
            libc::SSTOP => 'T',
            libc::SZOMB => 'Z',
            _ => '?',
        };
        // Task times are in Mach absolute-time units; convert to microseconds.
        let ticks = task.as_ref().map_or(0, |t| {
            let mach = u128::from(t.pti_total_user) + u128::from(t.pti_total_system);
            u64::try_from(mach * u128::from(numer) / u128::from(denom) / 1000).unwrap_or(u64::MAX)
        });
        let command = arguments(pid, &mut args)
            .filter(|c| !c.is_empty())
            .or_else(|| executable(pid))
            .unwrap_or_default();
        let process = Process {
            pid,
            ppid: i32::try_from(bsd.pbi_ppid).unwrap_or_default(),
            name: printable(&name),
            command: printable(&command).into_boxed_str(),
            state,
            nice: bsd.pbi_nice,
            threads: task
                .as_ref()
                .map_or(0, |t| u64::try_from(t.pti_threadnum).unwrap_or_default()),
            start: start_micros(&bsd),
            rss: task.as_ref().map_or(0, |t| t.pti_resident_size),
            kernel: pid == 0,
            ..Process::default()
        };
        f(process, bsd.pbi_uid, ticks);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_own_process_and_system_counters() {
        let pid = std::process::id() as i32;
        let start = start_ticks(pid).unwrap();
        let mut found = None;
        assert!(each_process(|p, uid, ticks| {
            if p.pid == pid {
                found = Some((p, uid, ticks));
            }
        }));
        let (p, uid, _) = found.unwrap();
        assert_eq!(p.start, start);
        assert_eq!(uid, unsafe { libc::getuid() });
        assert!(p.rss > 0 && p.threads > 0 && !p.command.is_empty());
        let cpus = cpu_times();
        assert!(cpus.len() >= 2 && cpus.last().unwrap().0.is_none());
        let mut system = System::default();
        fill(&mut system);
        assert!(system.mem_total > 0 && system.mem_used > 0 && system.uptime > 0);
        assert!(mounts().iter().any(|m| m.path == "/"));
        assert!(net_counters().0.iter().any(|(name, _, _)| name == "lo0"));
    }

    #[test]
    fn routing_messages_stop_at_truncated_records() {
        let buf = [6u8, 0, 1, 2, 3, 4, 5, 0, 9, 9];
        let parsed: Vec<_> = messages(&buf).collect();
        assert_eq!(parsed, [&buf[..6]]);
        assert_eq!(messages(&[2, 0]).count(), 0);
    }
}
