use crate::{
    model::{Action, Dashboard, Gpu, Process, Sort, System},
    process,
    settings::{Settings, MAX_MS, MIN_MS, PRESETS},
    system,
};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::{Position, Rect};
use std::{
    collections::{HashSet, VecDeque},
    io,
    time::{Duration, Instant},
};

pub enum Modal {
    Menu,
    Help,
    Options,
    Signal {
        pid: i32,
        start: u64,
        name: String,
        buf: String,
    },
    Confirm {
        pid: i32,
        start: u64,
        name: String,
        signal: i32,
    },
}

pub const OPTIONS: [(&str, char); 10] = [
    ("Update interval", '+'),
    ("Show disks", 'd'),
    ("Disk I/O", 'i'),
    ("Show GPUs", '5'),
    ("Tree view", 'e'),
    ("Reverse order", 'r'),
    ("Per-core CPU", 'c'),
    ("Memory in bytes", '%'),
    ("Hide kernel threads", 'K'),
    ("Basic colors", 'L'),
];

#[derive(Default)]
pub struct App {
    pub settings: Settings,
    pub modal: Option<Modal>,
    pub choice: usize,
    pub modal_area: Rect,
    pub quit: bool,
    pub expires: Option<Instant>,
    collapsed: HashSet<i32>,
    filter_origin: (String, Option<(i32, u64)>, usize),
}

impl App {
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    pub fn system(&mut self, sys: System) {
        let d = &mut self.settings.d;
        let rescale = d.per_core && d.system.cores.len() != sys.cores.len();
        let find = |name: &str| sys.networks.iter().position(|net| net.name == name);
        let index = find(&self.settings.iface)
            .or_else(|| d.system.networks.get(d.network).and_then(|n| find(&n.name)))
            .or_else(|| {
                sys.networks
                    .iter()
                    .position(|n| !system::is_loopback(&n.name) && !n.ip.is_empty())
            })
            .or_else(|| {
                sys.networks
                    .iter()
                    .position(|n| !system::is_loopback(&n.name))
            })
            .unwrap_or_default();
        if d.system.networks.get(d.network).map(|n| &n.name)
            != sys.networks.get(index).map(|n| &n.name)
        {
            reset_network(d);
        }
        d.network = index;
        d.system = sys;
        let net = d.system.networks.get(index);
        let pct = |v: u64| (v as f64 * 100.0 / d.system.mem_total.max(1) as f64).round() as u64;
        let h = &mut d.history;
        h.disk_busy.retain(|mount, _| {
            d.system
                .disks
                .iter()
                .any(|disk| disk.mount == *mount && disk.busy.is_some())
        });
        for disk in &d.system.disks {
            if let Some(busy) = disk.busy {
                append(
                    h.disk_busy.entry(disk.mount.clone()).or_default(),
                    busy,
                    360,
                );
            }
        }
        h.cores.resize_with(d.system.cores.len(), VecDeque::new);
        for (hist, value) in h.cores.iter_mut().zip(&d.system.cores) {
            append(hist, value.round() as u64, 40);
        }
        for (hist, value) in [
            (&mut h.cpu, d.system.cpu.round() as u64),
            (
                &mut h.temp,
                d.system.temp_c.unwrap_or_default().round() as u64,
            ),
            (&mut h.mem, pct(d.system.mem_used)),
            (&mut h.available, pct(d.system.mem_available)),
            (&mut h.cached, pct(d.system.mem_cached)),
            (&mut h.free, pct(d.system.mem_free)),
            (&mut h.down, net.map_or(0, |n| n.down_bps)),
            (&mut h.up, net.map_or(0, |n| n.up_bps)),
        ] {
            append(hist, value, 360);
        }
        if rescale {
            self.rebuild(self.selected().map(identity));
        }
    }

    pub fn gpus(&mut self, gpus: Vec<Gpu>) {
        let d = &mut self.settings.d;
        d.history.gpus.resize_with(gpus.len(), VecDeque::new);
        for (hist, gpu) in d.history.gpus.iter_mut().zip(&gpus) {
            append(hist, gpu.utilization.unwrap_or_default().into(), 360);
        }
        d.gpus = gpus;
    }

    fn selected(&self) -> Option<&Process> {
        let d = &self.settings.d;
        d.rows.get(d.selected).map(|r| &d.processes[r.index])
    }

    pub fn processes(&mut self, processes: Vec<Process>) {
        let id = self.selected().map(identity);
        if !self.collapsed.is_empty() {
            let live: HashSet<_> = processes.iter().map(identity).collect();
            self.collapsed = self
                .settings
                .d
                .processes
                .iter()
                .filter(|p| self.collapsed.contains(&p.pid) && live.contains(&identity(p)))
                .map(|p| p.pid)
                .collect();
        }
        self.settings.d.processes = processes;
        let d = &mut self.settings.d;
        if let Some(id) = d.detail {
            if let Some(p) = d.processes.iter().find(|p| identity(p) == id) {
                append(&mut d.history.detail_mem, p.rss, 360);
            }
        }
        self.rebuild(id);
    }

    fn rebuild(&mut self, id: Option<(i32, u64)>) {
        let d = &mut self.settings.d;
        process::rebuild(d, &self.collapsed, self.settings.hide_kernel);
        if let Some(id) = id {
            if let Some(i) = d
                .rows
                .iter()
                .position(|r| identity(&d.processes[r.index]) == id)
            {
                d.selected = i;
            }
        }
    }

    fn flash(&mut self, text: impl Into<String>) {
        self.settings.d.status = text.into();
        self.expires = Some(Instant::now() + Duration::from_secs(3));
    }

    pub fn input(&mut self, event: Event) -> bool {
        use KeyCode::*;
        let key = match event {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                if k.modifiers.contains(KeyModifiers::CONTROL) {
                    match k.code {
                        Char('c') => {
                            self.quit = true;
                            return true;
                        }
                        Char('u') if self.settings.d.editing => Char('\x15'),
                        _ => return false,
                    }
                } else {
                    k.code
                }
            }
            Event::Paste(text) if self.settings.d.editing => {
                let d = &mut self.settings.d;
                for c in text.chars().filter(|c| !c.is_control()) {
                    if d.query.len() + c.len_utf8() > 4096 {
                        break;
                    }
                    d.query.insert(d.filter_cursor, c);
                    d.filter_cursor += c.len_utf8();
                }
                self.rebuild(self.selected().map(identity));
                return true;
            }
            Event::Mouse(m) => {
                let pos = Position::new(m.column, m.row);
                match m.kind {
                    MouseEventKind::ScrollUp => Up,
                    MouseEventKind::ScrollDown => Down,
                    MouseEventKind::Down(MouseButton::Left) => {
                        if self.modal.is_some() {
                            if !self.modal_area.contains(pos) {
                                Esc
                            } else if matches!(self.modal, Some(Modal::Menu | Modal::Options)) {
                                let offset = m.row - self.modal_area.y;
                                let count = self.choice_count();
                                if offset == 0 || offset as usize > count {
                                    return false;
                                }
                                self.choice = offset as usize - 1;
                                Enter
                            } else {
                                return false;
                            }
                        } else if self.settings.d.editing {
                            Esc
                        } else {
                            let d = &mut self.settings.d;
                            let Some(&(_, action)) =
                                d.targets.iter().find(|(rect, _)| rect.contains(pos))
                            else {
                                return false;
                            };
                            match action {
                                Action::Key(c) => Char(c),
                                Action::Left => Left,
                                Action::Right => Right,
                                Action::ClearFilter => Delete,
                                Action::Interval(increase) => {
                                    change_interval(d, increase);
                                    return true;
                                }
                                Action::Scroll(start) => {
                                    let offset = d.selected.saturating_sub(d.scroll);
                                    d.scroll = start.min(d.rows.len().saturating_sub(d.page));
                                    d.selected =
                                        (d.scroll + offset).min(d.rows.len().saturating_sub(1));
                                    return true;
                                }
                                Action::Detail => Enter,
                                Action::HideDetail => {
                                    d.detail = None;
                                    d.history.detail_mem.clear();
                                    return true;
                                }
                                Action::Row(i) if i == d.selected => Enter,
                                Action::Row(i) => {
                                    d.selected = i.min(d.rows.len().saturating_sub(1));
                                    return true;
                                }
                                Action::Sort(s) => {
                                    if !d.tree {
                                        d.reverse = d.sort == s && !d.reverse;
                                        d.sort = s;
                                        self.rebuild(self.selected().map(identity));
                                    }
                                    return true;
                                }
                            }
                        }
                    }
                    _ => return false,
                }
            }
            Event::Resize(..) => return true,
            _ => return false,
        };
        if self.modal.is_some() {
            self.modal_key(key);
        } else if self.settings.d.editing {
            self.filter_key(key);
        } else {
            self.key(key);
        }
        true
    }

    fn filter_key(&mut self, key: KeyCode) {
        let mut id = self.selected().map(identity);
        let d = &mut self.settings.d;
        let pos = d.filter_cursor;
        let prev = d.query[..pos]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = pos + d.query[pos..].chars().next().map_or(0, char::len_utf8);
        match key {
            KeyCode::Enter => {
                d.editing = false;
                return;
            }
            KeyCode::Esc => {
                (d.query, id, d.scroll) = std::mem::take(&mut self.filter_origin);
                d.editing = false;
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End => {
                d.filter_cursor = match key {
                    KeyCode::Left => prev,
                    KeyCode::Right => next,
                    KeyCode::Home => 0,
                    _ => d.query.len(),
                };
                return;
            }
            KeyCode::Backspace => {
                d.query.drain(prev..pos);
                d.filter_cursor = prev;
            }
            KeyCode::Delete => {
                d.query.drain(pos..next);
            }
            KeyCode::Char('\x15') => {
                d.query.clear();
                d.filter_cursor = 0;
            }
            KeyCode::Char(c) if !c.is_control() && d.query.len() + c.len_utf8() <= 4096 => {
                d.query.insert(pos, c);
                d.filter_cursor += c.len_utf8();
            }
            _ => return,
        }
        self.rebuild(id);
    }

    fn key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let id = self.selected().map(identity);
        let d = &mut self.settings.d;
        let last = d.rows.len().saturating_sub(1);
        match key {
            Char('q') => self.quit = true,
            Char('h' | '?') | F(1) => self.modal = Some(Modal::Help),
            Char('o') | F(2) => {
                self.choice = 0;
                self.modal = Some(Modal::Options);
            }
            Char('m') | Esc => {
                self.choice = 0;
                self.modal = Some(Modal::Menu);
            }
            Char(c @ '1'..='4') => {
                let i = (c as u8 - b'1') as usize;
                d.panels[i] = !d.panels[i];
                d.preset = None;
            }
            Char('5') => d.show_gpu = !d.show_gpu,
            Char('d') => d.show_disks = !d.show_disks,
            Char('i') => d.io_mode = !d.io_mode,
            Char('L') => d.low_color = !d.low_color,
            Char('p' | 'P') => {
                let next = if key == Char('p') {
                    d.preset.map_or(0, |i| i + 1)
                } else {
                    d.preset.unwrap_or(0) + PRESETS.len() - 1
                };
                self.settings.apply_preset(next % PRESETS.len());
            }
            Char('b' | 'n') if !d.system.networks.is_empty() => {
                let len = d.system.networks.len();
                d.network = (d.network + if key == Char('n') { 1 } else { len - 1 }) % len;
                self.settings
                    .iface
                    .clone_from(&d.system.networks[d.network].name);
                reset_network(d);
            }
            Char('a') => d.net_auto = !d.net_auto,
            Char('y') => d.net_sync = !d.net_sync,
            Char('z') => {
                if let Some(n) = d.system.networks.get(d.network) {
                    d.net_zero = (n.rx, n.tx);
                }
            }
            Char(' ' | '+' | '-') if d.tree && d.panels[3] => {
                if let Some((pid, _)) = id {
                    if key == Char('+') || (key == Char(' ') && self.collapsed.contains(&pid)) {
                        self.collapsed.remove(&pid);
                    } else {
                        self.collapsed.insert(pid);
                    }
                    self.rebuild(id);
                }
            }
            Char(' ' | 'w') => d.paused = !d.paused,
            Char('+' | '-') => change_interval(d, key == Char('+')),
            Up => d.selected = d.selected.saturating_sub(1),
            Down => d.selected = (d.selected + 1).min(last),
            PageUp => d.selected = d.selected.saturating_sub(d.page.max(1)),
            PageDown => d.selected = (d.selected + d.page.max(1)).min(last),
            Home => d.selected = 0,
            End => d.selected = last,
            Enter => {
                d.detail = if d.detail == id { None } else { id };
                d.history.detail_mem.clear();
                if d.detail.is_some() {
                    let row = &d.rows[d.selected];
                    d.history.detail_mem.push_back(d.processes[row.index].rss);
                }
            }
            Char('f' | '/') => {
                if !d.panels[3] {
                    d.preset = None;
                }
                d.panels[3] = true;
                self.filter_origin = (d.query.clone(), id, d.scroll);
                d.filter_cursor = d.query.len();
                d.editing = true;
            }
            Char('t' | 'k' | 's') if d.panels[3] => {
                if let Some(p) = self.selected() {
                    let (pid, start) = identity(p);
                    let name = p.name.clone();
                    self.modal = Some(if key == Char('s') {
                        Modal::Signal {
                            pid,
                            start,
                            name,
                            buf: String::new(),
                        }
                    } else {
                        let signal = if key == Char('k') {
                            libc::SIGKILL
                        } else {
                            libc::SIGTERM
                        };
                        Modal::Confirm {
                            pid,
                            start,
                            name,
                            signal,
                        }
                    });
                }
            }
            Char('%') => d.mem_bytes = !d.mem_bytes,
            _ => {
                match key {
                    Left | Right if !d.tree => {
                        let i = Sort::ALL.iter().position(|s| *s == d.sort).unwrap();
                        let len = Sort::ALL.len();
                        d.sort = Sort::ALL[(i + if key == Right { 1 } else { len - 1 }) % len];
                    }
                    Char('e') => d.tree = !d.tree,
                    Char('r') => d.reverse = !d.reverse,
                    Char('c') => d.per_core = !d.per_core,
                    Char('K') => self.settings.hide_kernel = !self.settings.hide_kernel,
                    Delete => d.query.clear(),
                    _ => return,
                }
                self.rebuild(id);
            }
        }
    }

    fn choice_count(&self) -> usize {
        if matches!(self.modal, Some(Modal::Options)) {
            OPTIONS.len()
        } else {
            3
        }
    }

    fn modal_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let count = self.choice_count();
        let Some(modal) = self.modal.take() else {
            return;
        };
        if matches!(key, Esc | Char('q')) {
            return;
        }
        match modal {
            Modal::Help => (),
            Modal::Confirm {
                pid,
                start,
                name,
                signal,
            } => {
                if key == Char('y') {
                    match send(pid, start, signal) {
                        Ok(()) => self.flash(format!("Sent signal {signal} to {name} ({pid})")),
                        Err(err) => self.flash(format!("{name} ({pid}): {err}")),
                    }
                }
            }
            Modal::Signal {
                pid,
                start,
                name,
                mut buf,
            } => {
                match key {
                    Char(c) if c.is_ascii_digit() && buf.len() < 2 => buf.push(c),
                    Backspace => {
                        buf.pop();
                    }
                    Enter => {
                        match buf.parse::<i32>() {
                            Ok(signal @ 1..=64) => {
                                self.modal = Some(Modal::Confirm {
                                    pid,
                                    start,
                                    name,
                                    signal,
                                });
                            }
                            _ => self.flash("Expected a signal number from 1 to 64"),
                        }
                        return;
                    }
                    _ => (),
                }
                self.modal = Some(Modal::Signal {
                    pid,
                    start,
                    name,
                    buf,
                });
            }
            Modal::Menu | Modal::Options => {
                match key {
                    Up => self.choice = (self.choice + count - 1) % count,
                    Down => self.choice = (self.choice + 1) % count,
                    Enter if matches!(modal, Modal::Menu) => {
                        match self.choice {
                            0 => self.modal = Some(Modal::Options),
                            1 => self.modal = Some(Modal::Help),
                            _ => self.quit = true,
                        }
                        return;
                    }
                    Left | Right | Enter | Char(' ') if matches!(modal, Modal::Options) => {
                        if self.choice == 0 {
                            change_interval(&mut self.settings.d, key != Left);
                        } else {
                            self.key(Char(OPTIONS[self.choice].1));
                        }
                    }
                    Char('m' | 'o') | F(2) => return,
                    _ => (),
                }
                self.modal = Some(modal);
            }
        }
    }
}

fn append(history: &mut VecDeque<u64>, value: u64, limit: usize) {
    if history.len() >= limit {
        history.pop_front();
    }
    history.push_back(value);
}

fn reset_network(d: &mut Dashboard) {
    d.history.down.clear();
    d.history.up.clear();
    d.net_zero = (0, 0);
}

fn change_interval(d: &mut Dashboard, increase: bool) {
    d.interval = if increase {
        (d.interval + 100).min(MAX_MS)
    } else {
        d.interval.saturating_sub(100).max(MIN_MS)
    };
}

fn identity(p: &Process) -> (i32, u64) {
    (p.pid, p.start)
}

#[cfg(target_os = "linux")]
fn send(pid: i32, start: u64, signal: i32) -> io::Result<()> {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    // Pin the task before checking start time. Never fall back to a potentially recycled PID.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
    if process::start_ticks(pid) != Some(start) {
        return Err(io::Error::from_raw_os_error(libc::ESRCH));
    }
    let result = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            fd.as_raw_fd(),
            signal,
            std::ptr::null::<libc::siginfo_t>(),
            0,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn send(pid: i32, start: u64, signal: i32) -> io::Result<()> {
    // kill() treats 0 and negative PIDs as process groups; only ever target one process.
    if pid <= 0 {
        return Err(io::Error::from_raw_os_error(libc::ESRCH));
    }
    // macOS has no pidfd, so the start-time check and kill() are two steps. macOS allocates
    // PIDs sequentially up to 99999, so reuse inside this window is very unlikely but possible.
    if process::start_ticks(pid) != Some(start) {
        return Err(io::Error::from_raw_os_error(libc::ESRCH));
    }
    if unsafe { libc::kill(pid, signal) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode::*, KeyEvent};

    fn app() -> App {
        let mut app = App::default();
        app.settings.d.sort = Sort::Pid;
        app.processes(vec![
            Process {
                pid: 3,
                start: 10,
                name: "café".into(),
                ..Process::default()
            },
            Process {
                pid: 5,
                start: 20,
                name: "worker".into(),
                ..Process::default()
            },
        ]);
        app
    }

    fn press(app: &mut App, keys: &[KeyCode]) {
        for key in keys {
            app.input(Event::Key(KeyEvent::from(*key)));
        }
    }

    #[test]
    fn live_filter_accepts_unicode_and_restores_selection() {
        let mut app = app();
        press(&mut app, &[End, Char('/'), Char('é'), Left, Char('f')]);
        assert_eq!(app.selected().unwrap().pid, 3);
        assert_eq!(app.settings.d.query, "fé");
        press(&mut app, &[Delete, Backspace]);
        assert!(app.settings.d.query.is_empty());
        app.input(Event::Paste("q\nk".into()));
        assert_eq!(app.settings.d.query, "qk");
        assert!(app.selected().is_none());
        press(&mut app, &[Esc]);
        assert_eq!(app.selected().unwrap().pid, 5);
        assert!(!app.quit && app.modal.is_none());
    }

    #[test]
    fn confirmation_tracks_process_instance_and_cancel_is_harmless() {
        let mut app = app();
        press(&mut app, &[Char('s'), Char('1')]);
        app.processes(vec![Process {
            pid: 3,
            start: 11,
            ..Process::default()
        }]);
        press(&mut app, &[Char('5'), Enter]);
        assert!(matches!(
            app.modal,
            Some(Modal::Confirm {
                pid: 3,
                start: 10,
                ..
            })
        ));
        press(&mut app, &[Esc]);
        assert!(app.modal.is_none());
        assert!(app.settings.d.status.is_empty());
    }

    #[test]
    fn sorting_and_refresh_keep_selected_identity() {
        let mut app = app();
        press(&mut app, &[End, Char('r'), Enter]);
        assert_eq!(app.settings.d.selected, 0);
        assert_eq!(app.settings.d.detail, Some((5, 20)));
        app.processes(vec![
            Process {
                pid: 8,
                ..Process::default()
            },
            Process {
                pid: 5,
                start: 20,
                ..Process::default()
            },
        ]);
        assert_eq!(app.settings.d.selected, 1);
        press(&mut app, &[Enter]);
        assert!(app.settings.d.detail.is_none());
    }

    #[test]
    fn network_history_resets_on_interface_changes_not_reordering() {
        use crate::model::Network;
        let mut app = app();
        let sample = |names: &[&str]| System {
            networks: names
                .iter()
                .map(|name| Network {
                    name: name.to_string(),
                    down_bps: 80,
                    rx: 123,
                    ..Network::default()
                })
                .collect(),
            ..System::default()
        };
        app.system(sample(&["lo", "eth0"]));
        press(&mut app, &[Char('z')]);
        app.system(sample(&["eth0", "lo"]));
        assert_eq!(app.settings.d.network, 0);
        assert_eq!(app.settings.d.history.down.len(), 2);
        assert_eq!(app.settings.d.net_zero.0, 123);
        press(&mut app, &[Char('n')]);
        assert_eq!(app.settings.d.net_zero.0, 0);
        assert!(app.settings.d.history.down.is_empty());
    }
}
