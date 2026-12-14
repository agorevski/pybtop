use crate::model::{Action, Dashboard, Sort};
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, BorderType},
    Frame,
};
use std::collections::VecDeque;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy)]
struct Palette {
    cpu: Color,
    mem: Color,
    net: Color,
    proc: Color,
    hot: Color,
    dim: Color,
}

impl Palette {
    fn new(low: bool) -> Self {
        let color = |basic, r, g, b| if low { basic } else { Color::Rgb(r, g, b) };
        Self {
            cpu: color(Color::Cyan, 92, 217, 237),
            mem: color(Color::Green, 143, 222, 142),
            net: color(Color::LightBlue, 126, 175, 255),
            proc: color(Color::Magenta, 221, 164, 255),
            hot: color(Color::Yellow, 255, 190, 108),
            dim: color(Color::DarkGray, 119, 137, 157),
        }
    }
}

fn bold(color: Color) -> Style {
    Style::default().fg(color).add_modifier(Modifier::BOLD)
}

fn width(s: &str) -> u16 {
    s.width().min(u16::MAX as usize) as u16
}

fn row(a: Rect, y: u16) -> Rect {
    Rect::new(a.x, a.y + y.min(a.height), a.width, u16::from(y < a.height))
}

fn cols(a: Rect, x: u16, w: u16) -> Rect {
    let x = x.min(a.width);
    Rect::new(a.x + x, a.y, w.min(a.width - x), a.height)
}

fn right(a: Rect, w: u16) -> Rect {
    cols(a, a.width.saturating_sub(w), w)
}

fn take_top(a: &mut Rect, height: u16) -> Rect {
    let top = Rect::new(a.x, a.y, a.width, height.min(a.height));
    a.y += top.height;
    a.height -= top.height;
    top
}

fn bytes(n: u64) -> String {
    let mut v = n as f64;
    for unit in ["B", "K", "M", "G", "T", "P", "E"] {
        if v < 1024.0 {
            return if v < 100.0 && unit != "B" {
                format!("{v:.1}{unit}")
            } else {
                format!("{v:.0}{unit}")
            };
        }
        v /= 1024.0;
    }
    unreachable!()
}

fn elapsed(s: u64) -> String {
    let time = format!("{:02}:{:02}:{:02}", s / 3600 % 24, s / 60 % 60, s % 60);
    if s < 86400 {
        time
    } else {
        format!("{}d {time}", s / 86400)
    }
}

fn percent(part: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        part as f64 * 100.0 / total as f64
    }
}

struct Ui<'a, 'b> {
    f: &'a mut Frame<'b>,
    hits: Vec<(Rect, Action)>,
    p: Palette,
}

pub fn draw(f: &mut Frame, d: &mut Dashboard) {
    d.targets.clear();
    d.page = 0;
    let mut ui = Ui {
        f,
        hits: std::mem::take(&mut d.targets),
        p: Palette::new(d.low_color),
    };
    ui.dashboard(d);
    d.targets = ui.hits;
}

impl Ui<'_, '_> {
    fn text(&mut self, a: Rect, s: impl AsRef<str>, style: impl Into<Style>) {
        if !a.is_empty() {
            self.f
                .buffer_mut()
                .set_stringn(a.x, a.y, s.as_ref(), a.width as usize, style);
        }
    }

    fn button(&mut self, a: Rect, label: &str, action: Action, color: Color) {
        let target = cols(row(a, 0), 0, width(label));
        if !target.is_empty() && target.width == width(label) {
            self.text(target, label, bold(color));
            self.hits.push((target, action));
        }
    }

    fn panel(&mut self, a: Rect, label: &str, key: char, color: Color) -> Rect {
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(color);
        let inner = block.inner(a);
        self.f.render_widget(block, a);
        self.button(cols(a, 2, a.width - 3), label, Action::Key(key), color);
        inner
    }

    fn meter(&mut self, a: Rect, value: f64, color: Color) {
        let n = (value.clamp(0.0, 100.0) * a.width as f64 / 100.0).round() as u16;
        self.text(
            a,
            "━".repeat(n as usize),
            if value >= 90.0 { self.p.hot } else { color },
        );
        self.text(
            cols(a, n, a.width),
            "┄".repeat((a.width - n) as usize),
            self.p.dim,
        );
    }

    fn graph(&mut self, a: Rect, series: &VecDeque<u64>, max: u64, color: Color) {
        // Eight levels per cell, newest sample at the right edge.
        const BARS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
        for (i, &v) in series.iter().rev().take(a.width as usize).enumerate() {
            let units = (v.min(max) as u128 * a.height as u128 * 8).div_ceil(max.max(1) as u128);
            let x = a.right() - 1 - i as u16;
            for y in 0..(units.div_ceil(8) as u16) {
                let bar = BARS[(units as usize - y as usize * 8).min(8)];
                self.f.buffer_mut()[(x, a.bottom() - 1 - y)]
                    .set_symbol(bar)
                    .set_fg(color);
            }
        }
    }

    fn dashboard(&mut self, d: &mut Dashboard) {
        let mut body = self.f.area();
        if body.width < 80 || body.height < 24 {
            self.text(
                row(body, body.height / 2),
                "Resize to 80×24 or larger  ·  q quit",
                self.p.hot,
            );
            return;
        }
        body.height -= 1;
        self.footer(Rect::new(body.x, body.bottom(), body.width, 1), d);
        let [cpu, mem, net, proc] = d.panels;
        let lower = mem || net || proc;
        let gpu = if d.show_gpu && !d.gpus.is_empty() {
            2 + d.gpus.len().min((body.height / 4) as usize) as u16
        } else {
            0
        };
        if cpu {
            let height = if lower {
                (body.height * 3 / 10).max(7)
            } else {
                body.height - gpu
            };
            self.cpu(take_top(&mut body, height), d);
        }
        if gpu > 0 {
            let height = if lower {
                gpu.min(body.height - 12)
            } else {
                gpu
            };
            self.gpu(take_top(&mut body, height), d);
        }
        if !lower && !cpu && gpu == 0 {
            self.text(
                row(body, body.height / 2),
                "  No panels visible. Press 1 CPU · 2 MEM · 3 NET · 4 PROC · 5 GPU",
                self.p.cpu,
            );
        }
        if proc {
            let left = if mem || net { body.width / 5 * 2 } else { 0 };
            self.processes(cols(body, left, body.width), d);
            body.width = left;
        }
        if mem && net && !proc {
            self.memory(cols(body, 0, body.width / 2), d);
            self.network(right(body, body.width - body.width / 2), d);
        } else {
            if mem {
                let height = if net {
                    body.height - (body.height * 2 / 5).max(6)
                } else {
                    body.height
                };
                self.memory(take_top(&mut body, height), d);
            }
            if net {
                self.network(body, d);
            }
        }
    }

    fn footer(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        if d.editing {
            if !d.panels[3] {
                self.filter(a, d);
            } else {
                self.text(
                    cols(a, 1, a.width - 2),
                    "Enter apply  Esc cancel  Ctrl+U clear  ← → move cursor",
                    p.cpu,
                );
            }
            return;
        }
        self.button(right(a, 7), "q quit", Action::Key('q'), p.hot);
        self.button(right(a, 16), "? help", Action::Key('?'), p.cpu);
        let space = if d.tree && d.panels[3] {
            "Space fold"
        } else if d.paused {
            "Space resume"
        } else {
            "Space pause"
        };
        self.button(right(a, 30), space, Action::Key(' '), p.mem);
        let left = cols(a, 1, a.width - 32);
        if !d.status.is_empty() {
            self.text(left, &d.status, bold(p.hot));
        } else {
            self.button(left, "m menu", Action::Key('m'), p.cpu);
            self.button(cols(left, 9, 9), "o options", Action::Key('o'), p.proc);
            self.button(cols(left, 21, 8), "p preset", Action::Key('p'), p.net);
            if d.tree && d.panels[3] {
                self.button(
                    cols(left, 32, 12),
                    if d.paused { "w resume" } else { "w pause" },
                    Action::Key('w'),
                    p.hot,
                );
            } else if d.paused {
                self.text(cols(left, 32, 8), "PAUSED", bold(p.hot));
            } else {
                self.text(cols(left, 32, 14), format!("{} ms", d.interval), p.dim);
            }
        }
    }

    fn cpu(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let s = &d.system;
        let inside = self.panel(a, " 1 CPU ", '1', p.cpu);
        self.text(cols(a, 10, a.width - 29), &s.cpu_name, bold(Color::Reset));
        let mut sensors = String::new();
        if s.freq_mhz > 0 {
            sensors.push_str(&format!(" {:.2} GHz ", s.freq_mhz as f64 / 1000.0));
        }
        if let Some(temp) = s.temp_c {
            sensors.push_str(&format!(" {temp:.0}°C "));
        }
        if let Some(battery) = &s.battery {
            sensors.push_str(&format!(" {battery} "));
        }
        self.text(cols(row(a, a.height - 1), 2, a.width - 4), sensors, p.hot);
        if !d.tree || !d.panels[3] {
            self.button(right(a, 18), " − ", Action::Key('-'), p.cpu);
            self.text(right(a, 15), format!("{}ms", d.interval), p.cpu);
            self.button(right(a, 4), " + ", Action::Key('+'), p.cpu);
        }
        if s.cores.is_empty() && d.history.cpu.is_empty() {
            self.text(inside, " Waiting for CPU samples…", p.dim);
            return;
        }
        let w = inside.width / 2;
        let mut chart = cols(inside, 0, w);
        chart.height -= 1;
        self.graph(chart, &d.history.cpu, 100, p.cpu);
        let [one, five, fifteen] = s.load;
        self.text(
            row(inside, chart.height),
            format!(
                " up {}  load {one:.2} {five:.2} {fifteen:.2}",
                elapsed(s.uptime)
            ),
            p.cpu,
        );
        let mut cores = cols(inside, w + 1, w - 1);
        let total = take_top(&mut cores, 1);
        self.text(total, "CPU", bold(p.cpu));
        self.meter(cols(total, 4, total.width - 11), s.cpu, p.cpu);
        self.text(right(total, 7), format!("{:5.1}%", s.cpu), bold(p.cpu));
        let count = s.cores.len();
        let columns = count
            .div_ceil(cores.height as usize)
            .clamp(1, (cores.width / 10) as usize);
        let size = cores.width / columns as u16;
        let limit = columns * cores.height as usize;
        for (i, &v) in s.cores.iter().take(limit).enumerate() {
            let cell = cols(
                row(cores, (i / columns) as u16),
                (i % columns) as u16 * size,
                size,
            );
            if i + 1 == limit && count > limit {
                self.text(cell, format!("+{} cores", count - i), p.dim);
                break;
            }
            self.text(cell, format!("{i:>3}"), p.dim);
            self.meter(cols(cell, 4, size - 9), v, p.cpu);
            self.text(
                right(cell, 5),
                format!("{v:3.0}%"),
                if v >= 90.0 { p.hot } else { p.cpu },
            );
        }
    }

    fn gpu(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let inside = self.panel(a, " 5 GPU ", '5', p.proc);
        for (i, gpu) in d.gpus.iter().take(inside.height as usize).enumerate() {
            let line = row(inside, i as u16);
            self.text(cols(line, 1, line.width - 52), &gpu.name, bold(p.proc));
            if let Some(value) = gpu.utilization {
                self.meter(cols(right(line, 50), 0, 8), value as f64, p.proc);
                self.text(right(line, 41), format!("{value:3}%"), p.proc);
            }
            self.text(
                right(line, 35),
                format!("VRAM {}/{}", bytes(gpu.mem_used), bytes(gpu.mem_total)),
                p.mem,
            );
            if let Some(temp) = gpu.temp_c {
                self.text(right(line, 16), format!("{temp}°C"), p.hot);
            }
            if let Some(power) = gpu.power_w {
                self.text(right(line, 9), format!("{power:.1} W"), p.cpu);
            }
        }
        if d.gpus.len() > inside.height as usize {
            self.text(
                cols(a, 10, 20),
                format!(" {} devices ", d.gpus.len()),
                p.proc,
            );
        }
    }

    fn memory(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let s = &d.system;
        let mut mem = self.panel(a, " 2 MEM ", '2', p.mem);
        self.button(
            right(a, 11),
            " d disks ",
            Action::Key('d'),
            if d.show_disks { p.mem } else { p.dim },
        );
        if d.show_disks {
            self.button(
                right(a, 19),
                " i I/O ",
                Action::Key('i'),
                if d.io_mode { p.hot } else { p.dim },
            );
        }
        if s.mem_total == 0 {
            self.text(mem, " Waiting for memory…", p.dim);
            return;
        }
        let disks = if d.show_disks && mem.width >= 52 {
            let disk = right(mem, mem.width / 2);
            mem.width -= disk.width + 1;
            disk
        } else if d.show_disks {
            let h = (mem.height / 2)
                .min(mem.height - 3)
                .min(s.disks.len().clamp(1, u16::MAX as usize) as u16);
            mem.height -= h;
            Rect::new(mem.x, mem.bottom(), mem.width, h)
        } else {
            Rect::default()
        };
        let used = percent(s.mem_used, s.mem_total);
        let summary = take_top(&mut mem, 1);
        self.text(
            summary,
            format!(" Used {} / {}", bytes(s.mem_used), bytes(s.mem_total)),
            bold(p.mem),
        );
        self.text(right(summary, 7), format!("{used:5.1}%"), p.mem);
        self.meter(take_top(&mut mem, 1), used, p.mem);
        let swap = format!(" Swap {} / {}", bytes(s.swap_used), bytes(s.swap_total));
        if mem.height >= 2 {
            self.text(
                take_top(&mut mem, 1),
                format!(
                    " Free {}  Cache {}",
                    bytes(s.mem_available),
                    bytes(s.mem_cached)
                ),
                p.cpu,
            );
        }
        if mem.height >= 2 {
            self.text(take_top(&mut mem, 1), &swap, p.proc);
        } else {
            self.text(cols(row(a, a.height - 1), 2, a.width - 4), &swap, p.proc);
        }
        self.graph(mem, &d.history.mem, 100, p.mem);
        if !disks.is_empty() && s.disks.is_empty() {
            self.text(disks, " No disks", p.dim);
        }
        for (i, disk) in s.disks.iter().take(disks.height as usize).enumerate() {
            let line = row(disks, i as u16);
            let values = if d.io_mode {
                format!("R {}/s W {}/s", bytes(disk.read_bps), bytes(disk.write_bps))
            } else {
                format!(
                    "{}/{} {:3.0}%",
                    bytes(disk.used),
                    bytes(disk.total),
                    percent(disk.used, disk.total)
                )
            };
            let w = line.width.saturating_sub(width(&values) + 2);
            self.text(cols(line, 1, w), &disk.mount, p.mem);
            self.text(right(line, width(&values)), values, Color::Reset);
        }
    }

    fn network(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let mut inside = self.panel(a, " 3 NET ", '3', p.net);
        self.button(right(a, 8), " b‹", Action::Key('b'), p.net);
        self.button(right(a, 5), "›n ", Action::Key('n'), p.net);
        let bottom = row(a, a.height - 1);
        self.button(
            cols(bottom, 2, 8),
            " a auto ",
            Action::Key('a'),
            if d.net_auto { p.net } else { p.dim },
        );
        self.button(
            cols(bottom, 11, 8),
            " y sync ",
            Action::Key('y'),
            if d.net_sync { p.net } else { p.dim },
        );
        self.button(cols(bottom, 20, 9), " z zero ", Action::Key('z'), p.net);
        let Some(n) = d.system.networks.get(d.network) else {
            self.text(inside, " No network interface", p.dim);
            return;
        };
        let label = format!("{} {}", n.name, n.ip);
        let title = cols(a, 10, a.width - 19);
        self.text(
            title,
            if width(&label) <= title.width {
                &label
            } else {
                &n.name
            },
            bold(p.net),
        );
        let h = &d.history;
        let scale = |series: &VecDeque<u64>| {
            if d.net_auto {
                series.iter().copied().max().unwrap_or(0).max(10240)
            } else {
                100 * 131072
            }
        };
        let down = scale(&h.down);
        let up = scale(&h.up);
        let first = inside.height / 2;
        for (arrow, rate, total, series, max, color, mut area) in [
            (
                "↓",
                n.down_bps,
                n.rx.saturating_sub(d.net_zero.0),
                &h.down,
                down,
                p.net,
                take_top(&mut inside, first),
            ),
            (
                "↑",
                n.up_bps,
                n.tx.saturating_sub(d.net_zero.1),
                &h.up,
                up,
                p.mem,
                inside,
            ),
        ] {
            let line = take_top(&mut area, 1);
            self.text(line, format!(" {arrow} {}/s", bytes(rate)), bold(color));
            self.text(right(line, 13), format!("Total {}", bytes(total)), color);
            self.graph(
                area,
                series,
                if d.net_sync { down.max(up) } else { max },
                color,
            );
        }
    }

    fn filter(&mut self, a: Rect, d: &Dashboard) {
        self.button(a, " / filter ", Action::Key('/'), self.p.hot);
        let field = cols(a, 10, a.width);
        let cursor = if d.editing { d.filter_cursor } else { 0 };
        let before = &d.query[..cursor];
        let mut start = 0;
        if width(before) >= field.width - 1 {
            let mut left = field.width - 2;
            for (i, c) in before.char_indices().rev() {
                let w = c.width().unwrap_or(0) as u16;
                if w > left {
                    start = i + c.len_utf8();
                    break;
                }
                left -= w;
            }
        }
        self.text(
            field,
            " ".repeat(field.width as usize),
            Style::default().bg(self.p.hot).fg(Color::Black),
        );
        self.text(field, &d.query[start..], Color::Black);
        if d.editing {
            self.f
                .set_cursor_position((field.x + width(&before[start..]), field.y));
        } else {
            self.hits.push((field, Action::Key('/')));
        }
    }

    fn detail(&mut self, a: Rect, d: &Dashboard, id: (i32, u64)) {
        let p = self.p;
        let Some(task) = d.processes.iter().find(|t| (t.pid, t.start) == id) else {
            self.text(a, format!(" PID {} exited", id.0), p.hot);
            return;
        };
        let cpu = task.cpu
            * if d.per_core {
                d.system.cores.len().max(1) as f64
            } else {
                1.0
            };
        self.text(
            a,
            format!(
                " {}  {}  {}  [{}]",
                task.pid, task.name, task.user, task.state
            ),
            bold(p.proc),
        );
        self.text(
            row(a, 1),
            format!(
                " PPID {}  nice {}  age {}",
                task.ppid,
                task.nice,
                elapsed(task.elapsed)
            ),
            p.cpu,
        );
        self.text(
            row(a, 2),
            format!(
                " CPU {cpu:.1}%  RSS {}  Threads {}",
                bytes(task.rss),
                task.threads
            ),
            p.mem,
        );
        self.text(
            row(a, 3),
            if task.command.is_empty() {
                &task.name
            } else {
                &task.command
            },
            p.dim,
        );
    }

    fn processes(&mut self, a: Rect, d: &mut Dashboard) {
        let p = self.p;
        let mut list = self.panel(a, " 4 PROC ", '4', p.proc);
        let bar = cols(row(a, 0), 11, a.width - 13);
        if d.editing || !d.query.is_empty() {
            self.filter(bar, d);
        } else {
            self.button(bar, " / filter ", Action::Key('/'), p.cpu);
            self.button(
                cols(bar, 11, 8),
                " e tree ",
                Action::Key('e'),
                if d.tree { p.hot } else { p.dim },
            );
            self.button(
                cols(bar, 20, 8),
                " c core ",
                Action::Key('c'),
                if d.per_core { p.hot } else { p.dim },
            );
            self.button(cols(bar, 29, 5), " % ", Action::Key('%'), p.mem);
        }
        if let Some(id) = d.detail {
            self.detail(take_top(&mut list, 4), d, id);
        }
        let header = take_top(&mut list, 1);
        d.page = list.height as usize;
        let count = d.rows.len();
        d.selected = d.selected.min(count.saturating_sub(1));
        d.scroll = d
            .scroll
            .min(count.saturating_sub(d.page))
            .clamp((d.selected + 1).saturating_sub(d.page), d.selected);
        let footer = row(a, a.height - 1);
        self.button(
            cols(footer, 2, 16),
            " Enter details ",
            Action::Detail,
            p.cpu,
        );
        let position = format!(" {}/{} ", (d.selected + 1).min(count), count);
        self.text(cols(footer, 18, a.width - 20), &position, p.proc);
        if !d.tree && width(&position) + 34 <= a.width {
            self.button(
                right(footer, 15),
                &format!(" {} ", d.sort.label()),
                Action::Key('r'),
                p.proc,
            );
        }
        let labels = columns(header, d);
        for &(cell, key, label) in &labels {
            let active = !d.tree && (d.sort == key || (key == Sort::Cpu && d.sort == Sort::Lazy));
            let desc = matches!(key, Sort::Memory | Sort::Cpu | Sort::Threads) != d.reverse;
            let arrow = if !active {
                ""
            } else if desc {
                "↓"
            } else {
                "↑"
            };
            let title = format!("{label}{arrow}");
            let target = if numeric(key) {
                right(cell, width(&title))
            } else {
                cols(cell, 0, width(&title))
            };
            if d.tree {
                self.text(target, title, bold(p.proc));
            } else {
                self.button(
                    target,
                    &title,
                    Action::Sort(key),
                    if active { p.hot } else { p.proc },
                );
            }
        }
        if count == 0 {
            self.text(
                list,
                if d.query.is_empty() {
                    " Waiting for processes…"
                } else {
                    " No matching processes"
                },
                p.hot,
            );
        }
        for (i, entry) in d.rows.iter().enumerate().skip(d.scroll).take(d.page) {
            let Some(task) = d.processes.get(entry.index) else {
                continue;
            };
            let line = row(list, (i - d.scroll) as u16);
            self.hits.push((line, Action::Row(i)));
            let selected = i == d.selected;
            if selected {
                self.f
                    .buffer_mut()
                    .set_style(line, bold(Color::Black).bg(p.proc));
            }
            for &(mut cell, key, _) in &labels {
                cell.y = line.y;
                let color = if selected {
                    Color::Black
                } else {
                    match key {
                        Sort::Cpu if entry.cpu >= 50.0 => p.hot,
                        Sort::Cpu => p.cpu,
                        Sort::Memory => p.mem,
                        Sort::Program if !task.kernel => Color::Reset,
                        _ => p.dim,
                    }
                };
                let value;
                let text = match key {
                    Sort::Program => {
                        if d.tree {
                            let indent =
                                entry.depth.saturating_mul(2).min((cell.width - 5) as usize);
                            let mark = if !entry.has_children {
                                "  "
                            } else if entry.collapsed {
                                "▸ "
                            } else {
                                "▾ "
                            };
                            self.text(cols(cell, indent as u16, 2), mark, color);
                            cell = cols(cell, indent as u16 + 2, cell.width);
                        }
                        task.name.as_str()
                    }
                    Sort::Command => task.command.as_str(),
                    Sort::User => task.user.as_str(),
                    _ => {
                        value = match key {
                            Sort::Pid => task.pid.to_string(),
                            Sort::Threads => entry.threads.to_string(),
                            Sort::Cpu => format!("{:.1}", entry.cpu),
                            Sort::Memory if d.mem_bytes => bytes(entry.rss),
                            Sort::Memory => {
                                format!("{:.1}", percent(entry.rss, d.system.mem_total))
                            }
                            _ => unreachable!(),
                        };
                        cell = right(cell, width(&value));
                        &value
                    }
                };
                self.text(cell, text, color);
            }
        }
    }
}

fn numeric(key: Sort) -> bool {
    matches!(key, Sort::Pid | Sort::Threads | Sort::Memory | Sort::Cpu)
}

fn columns(header: Rect, d: &Dashboard) -> Vec<(Rect, Sort, &'static str)> {
    let threads = if header.width >= 68 { 6 } else { 0 };
    let user = if header.width >= 70 { 11 } else { 8 };
    let flexible = header.width - 8 - threads - user - 7 - 7;
    let command = if header.width >= 56 { flexible / 2 } else { 0 };
    let mut x = 0;
    let mut result = Vec::with_capacity(7);
    for (w, key, label) in [
        (8, Sort::Pid, "PID"),
        (
            flexible - command,
            Sort::Program,
            if d.tree { "Tree" } else { "Program" },
        ),
        (command, Sort::Command, "Command"),
        (threads, Sort::Threads, "Thr"),
        (user, Sort::User, "User"),
        (7, Sort::Memory, if d.mem_bytes { "MemB" } else { "Mem%" }),
        (7, Sort::Cpu, "CPU%"),
    ] {
        if w > 0 {
            result.push((cols(header, x, w - 1), key, label));
            x += w;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Gpu, Network, Process, ProcessRow};
    use ratatui::{backend::TestBackend, Terminal};

    fn render(d: &mut Dashboard, w: u16, h: u16) -> Terminal<TestBackend> {
        let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
        t.draw(|f| draw(f, d)).unwrap();
        t
    }

    fn target(d: &Dashboard, action: Action) -> Rect {
        d.targets.iter().find(|(_, a)| *a == action).unwrap().0
    }

    #[test]
    fn compact_layout_scrolls_to_absolute_row_even_with_details_and_gpu() {
        let mut d = Dashboard {
            panels: [true; 4],
            gpus: vec![Gpu::default()],
            show_gpu: true,
            show_disks: true,
            processes: (0..100)
                .map(|pid| Process {
                    pid,
                    name: format!("task{pid}"),
                    ..Default::default()
                })
                .collect(),
            rows: (0..100)
                .map(|index| ProcessRow {
                    index,
                    ..Default::default()
                })
                .collect(),
            selected: 99,
            detail: Some((99, 0)),
            ..Default::default()
        };
        let terminal = render(&mut d, 80, 24);
        let last = target(&d, Action::Row(99));
        assert_eq!(d.scroll + d.page, 100);
        assert_eq!(last.y, 21);
        let cpu = target(&d, Action::Sort(Sort::Cpu));
        assert_eq!(
            terminal.backend().buffer()[(cpu.right() - 1, cpu.y)].symbol(),
            "↓"
        );
        assert_eq!(target(&d, Action::Row(d.scroll)).y, cpu.y + 1);
        d.selected = 0;
        d.tree = true;
        render(&mut d, 120, 40);
        assert_eq!(d.scroll, 0);
        assert!(!d
            .targets
            .iter()
            .any(|(_, a)| matches!(a, Action::Sort(_) | Action::Row(99))));
        render(&mut d, 79, 24);
        assert!(d.targets.is_empty());
        assert_eq!(d.page, 0);
    }

    #[test]
    fn filter_scrolls_by_display_cells_and_shows_the_edit_position() {
        let mut d = Dashboard {
            panels: [true; 4],
            editing: true,
            query: format!("{}界x", "λ".repeat(80)),
            ..Default::default()
        };
        d.filter_cursor = d.query.len() - 1;
        let mut t = render(&mut d, 80, 24);
        let cursor = t.get_cursor_position().unwrap();
        assert_eq!(t.backend().buffer()[cursor].symbol(), "x");
        assert_eq!(
            t.backend().buffer()[(cursor.x - 2, cursor.y)].symbol(),
            "界"
        );
        d.filter_cursor = 2;
        t.draw(|f| draw(f, &mut d)).unwrap();
        let cursor = t.get_cursor_position().unwrap();
        assert_eq!(cursor.x, target(&d, Action::Key('/')).right() + 1);
        assert_eq!(t.backend().buffer()[cursor].symbol(), "λ");
    }

    #[test]
    fn network_history_is_right_aligned_and_can_share_a_scale() {
        let mut d = Dashboard {
            panels: [false, false, true, false],
            net_auto: true,
            low_color: true,
            ..Default::default()
        };
        d.system.networks.push(Network::default());
        d.history.down.push_back(1 << 20);
        d.history.up.push_back(1 << 19);
        let t = render(&mut d, 80, 24);
        let b = t.backend().buffer();
        assert_eq!(b[(78, 13)].symbol(), "█");
        assert_eq!(b[(77, 13)].symbol(), " ");
        assert!(!b.content.iter().any(|c| matches!(c.fg, Color::Rgb(..))));
        d.net_sync = true;
        let t = render(&mut d, 80, 24);
        let b = t.backend().buffer();
        assert_eq!(b[(78, 13)].symbol(), " ");
        assert_eq!(b[(78, 21)].symbol(), "█");
    }
}
