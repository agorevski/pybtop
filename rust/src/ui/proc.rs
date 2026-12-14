use super::*;
use crate::model::Process;
use std::borrow::Cow;

const DETAIL_ROWS: u16 = 8;

fn prefix(s: &str, mut room: u16) -> &str {
    for (i, ch) in s.char_indices() {
        let n = ch.width().unwrap_or(0) as u16;
        if n > room {
            return &s[..i];
        }
        room -= n;
    }
    s
}

fn centered(a: Rect, s: &str) -> Rect {
    cols(a, a.width.saturating_sub(width(s)) / 2, a.width)
}

fn command(task: &Process) -> Cow<'_, str> {
    if task.command.is_empty() {
        format!("[{}]", task.name).into()
    } else {
        task.command.as_ref().into()
    }
}

fn cpu_text(cpu: f64) -> String {
    if cpu >= 10000.0 {
        return format!("{}k", cpu as u64 / 1000);
    }
    let mut text = format!("{cpu:.6}");
    text.truncate(if cpu < 10.0 || (100.0..1000.0).contains(&cpu) {
        3
    } else {
        4
    });
    text
}

fn columns(header: Rect, d: &Dashboard) -> [(Rect, Sort, &'static str); 7] {
    let w = header.width + 2;
    let (user, threads) = if w < 75 { (5, 0) } else { (10, 4) };
    let free = w - user - 32 - if threads == 0 { 0 } else { threads + 1 };
    let program = if w > 70 {
        16
    } else if w > 55 {
        8
    } else {
        free
    };
    let mut x = 0;
    [
        (8, Sort::Pid, "Pid:"),
        (
            program,
            Sort::Program,
            if d.tree {
                "Tree:"
            } else if program < 8 {
                "Prog:"
            } else {
                "Program:"
            },
        ),
        (free - program, Sort::Command, "Command:"),
        (threads, Sort::Threads, "Thr:"),
        (user, Sort::User, "User:"),
        (5, Sort::Memory, if d.mem_bytes { "MemB" } else { "Mem%" }),
        (10, Sort::Cpu, "Cpu%"),
    ]
    .map(|(size, key, label)| {
        let cell = cols(header, x, size);
        if size > 0 {
            x += size + 1;
        }
        (cell, key, label)
    })
}

impl Ui<'_, '_> {
    pub(super) fn processes(&mut self, a: Rect, d: &mut Dashboard) {
        let p = self.p;
        let count = d.rows.len();
        d.selected = d.selected.min(count.saturating_sub(1));
        let mut list = self.panel(a, if d.detail.is_some() { "" } else { "proc" }, '4', p.proc);
        if let Some(id) = d.detail {
            self.proc_detail(a, d, id);
            take_top(&mut list, DETAIL_ROWS);
        }

        self.proc_toolbar(row(a, list.y - a.y - 1), d);
        self.proc_footer(row(a, a.height - 1), d);
        let header = take_top(&mut list, 1);
        let columns = columns(header, d);
        for &(cell, key, label) in &columns {
            if cell.is_empty() {
                continue;
            }
            let active = !d.tree && (key == d.sort || (key == Sort::Cpu && d.sort == Sort::Lazy));
            let title = if active {
                let descending = matches!(key, Sort::Threads | Sort::Memory | Sort::Cpu);
                let arrow = if descending != d.reverse {
                    '↓'
                } else {
                    '↑'
                };
                match label.strip_suffix(':') {
                    Some(name) => format!("{name}{arrow}"),
                    None => format!("{arrow}{label}"),
                }
            } else {
                label.to_owned()
            };
            let target = if matches!(key, Sort::Pid | Sort::Threads | Sort::Memory | Sort::Cpu) {
                right(cell, width(&title))
            } else {
                cols(cell, 0, width(&title))
            };
            if d.tree {
                self.text(target, title, bold(p.title));
            } else {
                self.button(
                    target,
                    &title,
                    Action::Sort(key),
                    if active { p.hot } else { p.title },
                );
            }
        }

        d.page = list.height as usize;
        d.scroll = d
            .scroll
            .min(count.saturating_sub(d.page))
            .clamp((d.selected + 1).saturating_sub(d.page), d.selected);
        if count == 0 {
            let message = if d.query.is_empty() {
                "No processes"
            } else if d.editing {
                "No matches · Ctrl+U to clear"
            } else {
                "No matches · Delete to clear"
            };
            self.text(centered(list, message), message, p.title);
            return;
        }
        if count > d.page {
            self.proc_scrollbar(right(header, 1), d);
            list.width -= 1;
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
                    .set_style(line, bold(p.selected_fg).bg(p.selected_bg));
            }
            let fg = if selected { p.selected_fg } else { p.main };
            for &(mut cell, key, _) in &columns {
                if cell.is_empty() {
                    continue;
                }
                cell.y = line.y;
                match key {
                    Sort::Pid => self.text(cell, format!("{:>8}", task.pid), fg),
                    Sort::Program => {
                        if d.tree {
                            let depth = entry.depth.min((cell.width - 5) as usize / 3);
                            let next = if d.reverse {
                                i.checked_sub(1)
                            } else {
                                Some(i + 1)
                            };
                            let last = next
                                .and_then(|j| d.rows.get(j))
                                .is_none_or(|r| r.depth < entry.depth);
                            let marker = if entry.collapsed {
                                "[+]─"
                            } else if entry.has_children {
                                "[-]─"
                            } else if last && entry.depth > 0 {
                                " └─ "
                            } else {
                                " ├─ "
                            };
                            self.text(cell, format!("{}{marker}", " │ ".repeat(depth)), fg);
                            cell = cols(cell, depth as u16 * 3 + 4, cell.width);
                        }
                        self.text(cell, &task.name, fg);
                    }
                    Sort::Command => self.text(cell, command(task), fg),
                    Sort::Threads => {
                        let n = entry.threads;
                        let text = if n > 9999 {
                            format!("{}K", n / 1000)
                        } else {
                            n.to_string()
                        };
                        self.text(right(cell, width(&text)), text, fg);
                    }
                    Sort::User if width(&task.user) > cell.width => {
                        self.text(cell, format!("{}+", prefix(&task.user, cell.width - 1)), fg);
                    }
                    Sort::User => self.text(cell, &task.user, fg),
                    Sort::Memory => {
                        let text = if d.mem_bytes {
                            bytes(entry.rss)
                        } else {
                            format!("{:.1}", percent(entry.rss, d.system.mem_total))
                        };
                        self.text(right(cell, width(&text)), text, fg);
                    }
                    Sort::Cpu => {
                        let graph = cols(cell, 0, 5);
                        self.text(graph, "⣀⣀⣀⣀⣀", p.dim);
                        self.proc_graph(graph, task, d);
                        self.text(right(cell, 4), format!("{:>4}", cpu_text(entry.cpu)), fg);
                    }
                    Sort::Lazy => unreachable!(),
                }
            }
        }
    }

    fn proc_graph(&mut self, a: Rect, task: &Process, d: &Dashboard) {
        let scale = if d.per_core {
            d.system.cores.len().max(1) as u64
        } else {
            1
        };
        let samples = task.cpu_history.newest_first().map(|n| n * scale);
        self.graph_samples(a, samples, 100, Gradient::Cpu, false);
    }

    fn proc_scrollbar(&mut self, top: Rect, d: &Dashboard) {
        let column = Rect::new(top.x, top.y, 1, 1 + d.page as u16);
        let end = d.rows.len() - d.page;
        let track = d.page.saturating_sub(2);
        let pos = ((d.scroll * d.page + end / 2) / end).min(track);
        self.button(
            top,
            "↑",
            Action::Scroll(d.scroll.saturating_sub(d.page)),
            self.p.main,
        );
        for n in 0..d.page - 1 {
            let cell = row(column, n as u16 + 1);
            let start = (n * end + track / 2) / track.max(1);
            self.hits.push((cell, Action::Scroll(start)));
            if n == pos {
                self.text(cell, "█", self.p.main);
            }
        }
        self.button(
            row(column, d.page as u16),
            "↓",
            Action::Scroll((d.scroll + d.page).min(end)),
            self.p.main,
        );
    }

    fn proc_toolbar(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        self.text(cols(a, 9, 1), "┐", p.proc);
        if d.editing {
            self.button(cols(a, 10, 8), "Filter: ", Action::Key('/'), p.hot);
            let field = cols(a, 18, a.width - 20);
            let before = &d.query[..d.filter_cursor];
            let mut room = field.width - 2;
            let mut start = 0;
            for (i, c) in before.char_indices().rev() {
                let n = c.width().unwrap_or(0) as u16;
                if n > room {
                    start = i + c.len_utf8();
                    break;
                }
                room -= n;
            }
            let text = prefix(&d.query[start..], field.width);
            let cursor = width(&before[start..]);
            self.text(field, text, p.title);
            self.f.set_cursor_position((field.x + cursor, field.y));
            self.text(cols(a, 18 + width(text).max(cursor + 1), 1), "┌", p.proc);
            if d.filter_cursor == d.query.len() {
                self.text(cols(field, cursor, 1), "▏", p.hot);
            }
            return;
        }
        let sort = d.sort.label();
        let x = a.width - width(sort) - 8;
        let mut left = x;
        for (threshold, offset, label, key) in [
            (35, 6, "tree", 'e'),
            (45, 15, "reverse", 'r'),
            (55, 25, "per-core", 'c'),
        ] {
            if a.width > threshold + width(sort) {
                left = x - offset;
                self.badge(cols(a, left, offset), label, key, p.proc, false);
            }
        }
        if d.query.is_empty() {
            self.button(cols(a, 10, 6), "filter", Action::Key('/'), p.title);
            self.text(cols(a, 10, 1), "f", bold(p.hot));
            self.text(cols(a, 16, 1), "┌", p.proc);
        } else {
            let room = left - 17;
            let query = if width(&d.query) > room {
                format!("{}…", prefix(&d.query, room - 1))
            } else {
                d.query.clone()
            };
            let label = format!("f {query}");
            let end = 10 + width(&label);
            self.button(cols(a, 10, left - 10), &label, Action::Key('/'), p.title);
            self.text(cols(a, 10, 1), "f", bold(p.hot));
            self.text(cols(a, end, 1), " ", p.hot);
            self.button(cols(a, end + 1, 3), "del", Action::ClearFilter, p.hot);
            self.text(cols(a, end + 4, 1), "┌", p.proc);
        }
        self.text(cols(a, x, 1), "┐", p.proc);
        self.button(cols(a, x + 1, 2), "< ", Action::Left, p.hot);
        self.text(cols(a, x + 3, width(sort)), sort, bold(p.title));
        self.button(right(a, 5), " >", Action::Right, p.hot);
        self.text(right(a, 3), "┌", p.proc);
    }

    fn proc_footer(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        self.text(cols(a, 1, 1), "┘", p.proc);
        if d.editing {
            let hint = "Enter apply · Esc cancel · Ctrl+U clear";
            self.text(cols(a, 2, width(hint)), hint, bold(p.hot));
            self.text(cols(a, 2 + width(hint), 1), "└", p.proc);
            return;
        }
        self.text(cols(a, 2, 1), "↑", bold(p.hot));
        self.text(cols(a, 3, 8), " select ", p.title);
        self.text(cols(a, 11, 1), "↓", bold(p.hot));
        self.text(cols(a, 12, 2), "└┘", p.proc);
        self.text(cols(a, 14, 5), "info ", p.title);
        self.text(cols(a, 19, 1), "↵", bold(p.hot));
        self.text(cols(a, 20, 1), "└", p.proc);
        let count = d.rows.len();
        if count > 0 {
            self.hits.push((cols(a, 14, 6), Action::Detail));
        }
        let position = format!("{}/{}", (d.selected + 1).min(count), count);
        let end = a.width - 3 - width(&position);
        self.proc_actions(
            cols(a, 21, end - 21),
            a.width > 60,
            a.width > 55,
            count > 0,
            true,
        );
        self.text(cols(a, end, 1), "┘", p.proc);
        self.text(cols(a, end + 1, width(&position)), position, bold(p.title));
        self.text(right(a, 2), "└", p.proc);
    }

    fn proc_actions(&mut self, a: Rect, terminate: bool, kill: bool, enabled: bool, bottom: bool) {
        let p = self.p;
        let mut x = 0;
        for (show, label, key) in [
            (terminate, "terminate", 't'),
            (kill, "kill", 'k'),
            (true, "signals", 's'),
        ] {
            if !show {
                continue;
            }
            let w = width(label) + 2;
            let cell = cols(a, x, w);
            if cell.width < w {
                break;
            }
            if enabled {
                self.badge(cell, label, key, p.proc, bottom);
            } else {
                self.text(cell, if bottom { "┘" } else { "┐" }, p.proc);
                self.text(cols(cell, 1, w - 2), label, p.dim);
                self.text(right(cell, 1), if bottom { "└" } else { "┌" }, p.proc);
            }
            x += w;
        }
    }

    fn proc_detail(&mut self, a: Rect, d: &Dashboard, id: (i32, u64)) {
        let p = self.p;
        let task = d.processes.iter().find(|t| (t.pid, t.start) == id);
        let split = (a.width / 3).max(a.width.saturating_sub(121));
        let chart = Rect::new(a.x + 1, a.y + 1, split - 1, DETAIL_ROWS - 1);
        let info = cols(a, split + 2, a.width - split - 3);
        let divider = row(a, DETAIL_ROWS);
        self.text(
            divider,
            format!("├{}┤", "─".repeat(a.width as usize - 2)),
            p.proc,
        );
        self.text(cols(divider, split, 1), "┴", p.divider);
        self.badge(cols(divider, 2, 7), "⁴proc", '4', p.proc, false);
        self.text(cols(divider, 3, 1), "⁴", bold(p.hot));
        self.text(cols(a, split, 1), "┬", p.proc);
        for i in 1..DETAIL_ROWS {
            self.text(cols(row(a, i), split, 1), "│", p.divider);
        }
        let pid = id.0.to_string();
        self.text(cols(a, 2, 1), "┐", p.proc);
        self.text(cols(a, 3, split - 4), &pid, bold(p.title));
        let name_x = 3 + width(&pid);
        self.text(cols(a, name_x, 1), "┌", p.proc);
        if let Some(t) = task {
            let name = prefix(&t.name, split.saturating_sub(name_x + 4));
            if !name.is_empty() {
                self.text(cols(a, name_x + 1, 1), "┐", p.proc);
                self.text(cols(a, name_x + 2, width(name)), name, bold(p.title));
                self.text(cols(a, name_x + 2 + width(name), 1), "┌", p.proc);
            }
        }
        let selected = d
            .rows
            .get(d.selected)
            .and_then(|r| d.processes.get(r.index));
        let enabled = selected.is_some_and(|t| (t.pid, t.start) == id);
        self.proc_actions(
            cols(info, 0, info.width - 9),
            a.width > 55,
            true,
            enabled,
            false,
        );
        self.text(right(a, 10), "┐", p.proc);
        self.button(right(a, 9), "hide ↵", Action::HideDetail, p.title);
        self.text(right(a, 4), "↵", bold(p.hot));
        self.text(right(a, 3), "┌", p.proc);

        let Some(task) = task else {
            self.text(row(info, 1), format!("PID {} exited", id.0), p.dim);
            return;
        };
        let status = match task.state {
            'R' => "Running",
            'S' => "Sleeping",
            'D' => "Waiting",
            'Z' => "Zombie",
            'T' => "Stopped",
            't' => "Tracing",
            'X' | 'x' => "Dead",
            'K' => "Wakekill",
            'P' => "Parked",
            _ => "Unknown",
        };
        let parent = d
            .processes
            .iter()
            .find(|t| t.pid == task.ppid)
            .map_or_else(|| task.ppid.to_string(), |t| t.name.clone());
        let items = [
            ("Status:", status.to_owned()),
            ("Elapsed:", elapsed(task.elapsed)),
            ("Parent:", parent),
            ("User:", task.user.to_string()),
            ("Threads:", task.threads.to_string()),
            ("Nice:", task.nice.to_string()),
        ];
        let fit = (info.width / 10).min(items.len() as u16);
        let size = info.width / fit;
        for (i, (label, value)) in items.iter().take(fit as usize).enumerate() {
            let field = cols(info, i as u16 * size, size);
            self.text(centered(row(field, 1), label), label, bold(p.title));
            let color = if i == 0 && task.state == 'R' {
                p.misc
            } else {
                p.main
            };
            self.text(centered(row(field, 2), value), value, color);
        }
        self.proc_graph(chart, task, d);
        let scale = if d.per_core {
            d.system.cores.len().max(1) as f64
        } else {
            1.0
        };
        self.text(
            chart,
            format!("{}%", cpu_text(task.cpu * scale)),
            bold(p.title),
        );
        for (i, letter) in ["C", "P", "U"].iter().enumerate() {
            self.text(row(chart, i as u16 + 2), letter, p.main);
        }
        let memory = row(info, 4);
        let third = memory.width.div_ceil(3);
        let pct = percent(task.rss, d.system.mem_total);
        let label = if fit > 4 { "Memory: " } else { "M:" };
        let text = format!("{label}{}% ", cpu_text(pct));
        self.text(
            right(cols(memory, 0, third - 2), width(&text)),
            text,
            bold(p.title),
        );
        let graph = cols(memory, third - 2, third);
        self.text(graph, "⣀".repeat(third as usize), p.dim);
        let rss = &d.history.detail_mem;
        let mut scale = rss
            .iter()
            .copied()
            .find(|&n| n != 0)
            .unwrap_or(task.rss)
            .saturating_mul(2);
        if d.system.mem_total > 0 {
            scale = scale.min(d.system.mem_total);
        }
        self.graph(graph, rss, scale, Gradient::Process, false);
        self.text(
            cols(memory, third * 2 - 1, third),
            bytes(task.rss),
            bold(p.title),
        );
        let cmd = command(task);
        let mut rest = cmd.as_ref();
        let chunk = info.width - 3;
        let offset = u16::from(width(rest) <= chunk);
        for (i, letter) in ["C", "M", "D"].iter().enumerate() {
            let y = i as u16 + 5;
            self.text(row(info, y), letter, p.main);
            if !rest.is_empty() {
                let line = prefix(rest, chunk);
                self.text(
                    centered(cols(row(info, y + offset), 2, chunk), line),
                    line,
                    p.main,
                );
                rest = &rest[line.len()..];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::ProcessRow;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn compact_columns_track_their_values_and_leave_the_scrollbar_clickable() {
        let mut d = Dashboard {
            query: "界".repeat(80),
            processes: vec![Process {
                pid: 1234,
                start: 7,
                name: "worker".into(),
                user: "alice".into(),
                command: "run".into(),
                ..Default::default()
            }],
            rows: (0..20)
                .map(|_| ProcessRow {
                    threads: 9876,
                    cpu: 12.3,
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        d.processes[0].cpu_history.push(100.0);
        d.processes[0].cpu_history.push(100.0);
        for w in [44, 55, 56, 70, 71, 74, 75, 90] {
            let mut t = Terminal::new(TestBackend::new(w, 16)).unwrap();
            t.draw(|f| {
                let mut ui = Ui {
                    f,
                    hits: Vec::new(),
                    p: Palette::new(true),
                };
                ui.processes(ui.f.area(), &mut d);
                d.targets = ui.hits;
            })
            .unwrap();
            let b = t.backend().buffer();
            let target = |action| {
                d.targets
                    .iter()
                    .find(|(_, a)| *a == action)
                    .map(|(r, _)| *r)
            };
            let cell = |key| target(Action::Sort(key));
            assert_eq!(cell(Sort::Command).is_some(), w > 55);
            assert_eq!(cell(Sort::Threads).is_some(), w >= 75);
            for (key, value) in [
                (Sort::Pid, "1"),
                (Sort::Program, "w"),
                (Sort::Command, "r"),
                (Sort::Threads, "9"),
                (Sort::User, "a"),
            ] {
                if let Some(rect) = cell(key) {
                    assert_eq!(b[(rect.x, 2)].symbol(), value);
                }
            }
            let cpu = cell(Sort::Cpu).unwrap();
            assert_eq!(b[(cpu.x, 1)].symbol(), "↓");
            assert_eq!(b[(cpu.x - 1, 2)].symbol(), "⣿");
            assert_eq!(b[(cpu.x + 1, 2)].symbol(), "1");
            assert!(target(Action::ClearFilter).unwrap().right() < target(Action::Left).unwrap().x);
            assert_eq!(target(Action::Row(0)).unwrap().right(), w - 2);
            assert_eq!(target(Action::Scroll(0)).unwrap().x, w - 2);
        }
    }
}
