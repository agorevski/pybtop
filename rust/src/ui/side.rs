use super::*;

fn human(n: u64, bits: bool) -> String {
    let units = if bits {
        ["bit", "Kib", "Mib", "Gib", "Tib", "Pib", "Eib"]
    } else {
        ["Byte", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"]
    };
    let mut value = n as f64 * if bits { 8.0 } else { 1.0 };
    let mut i = 0;
    while value >= 1024.0 {
        value /= 1024.0;
        i += 1;
    }
    let precision = if i == 0 || value >= 100.0 {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };
    format!("{value:.precision$} {}", units[i])
}

impl Ui<'_, '_> {
    pub(super) fn memory(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let mut mem = self.panel(a, "mem", '2', p.mem);
        if mem.is_empty() {
            return;
        }
        if d.show_disks && a.width >= 30 {
            let split = (a.width - 3).div_ceil(2).next_multiple_of(2);
            let mut divider = cols(a, split, 1);
            self.text(take_top(&mut divider, 1), "┬", p.mem);
            for _ in 0..mem.height {
                self.text(take_top(&mut divider, 1), "│", p.divider);
            }
            self.text(divider, "┴", p.divider);
            self.badge(cols(a, split + 2, 7), "disks", 'd', p.mem, false);
            self.badge(right(a, 6), "io", 'i', p.mem, false);
            if d.io_mode {
                self.text(right(a, 5), "io", bold(p.hot));
            }
            self.disk_rows(cols(mem, split, mem.width), d);
            mem.width = split - 1;
        } else {
            self.badge(right(a, 9), "disks", 'd', p.mem, false);
            if d.system.swap_total > 0 {
                let swap = format!(
                    "┘Swap {}/{}└",
                    bytes(d.system.swap_used),
                    bytes(d.system.swap_total)
                );
                self.text(cols(row(a, a.height - 1), 2, mem.width - 1), swap, p.title);
            }
        }
        self.mem_stats(mem, d);
    }

    fn separator(&mut self, line: Rect, disk: bool) {
        if line.is_empty() {
            return;
        }
        let p = self.p;
        let left = Rect::new(line.x - 1, line.y, 1, 1);
        let end = Rect::new(line.right(), line.y, 1, 1);
        self.text(left, "├", if disk { p.divider } else { p.mem });
        self.text(line, "─".repeat(line.width as usize), p.divider);
        let joint = self.f.buffer_mut()[(end.x, end.y)].symbol() == "├";
        self.text(end, if joint { "┼" } else { "┤" }, p.mem);
    }

    fn mem_stats(&mut self, mut area: Rect, d: &Dashboard) {
        let p = self.p;
        let s = &d.system;
        let h = &d.history;
        if s.mem_total == 0 {
            self.text(area, " Waiting for memory…", p.dim);
            return;
        }
        let total = take_top(&mut area, 1);
        self.text(total, " Total:", bold(p.title));
        let size = human(s.mem_total, false);
        self.text(right(total, width(&size) + 1), size, p.title);
        let tall = area.height >= 8;
        let graph_h = if tall { (area.height - 4) / 4 } else { 1 };
        for (label, value, history, gradient) in [
            ("Used", s.mem_used, &h.mem, Gradient::Used),
            (
                "Available",
                s.mem_available,
                &h.available,
                Gradient::Available,
            ),
            ("Cached", s.mem_cached, &h.cached, Gradient::Cached),
            ("Free", s.mem_free, &h.free, Gradient::Free),
        ] {
            if area.is_empty() {
                break;
            }
            let size = human(value, false);
            if tall {
                let header = take_top(&mut area, 1);
                self.separator(header, false);
                let title = &label[..label.len().min(if area.width > 20 { 10 } else { 5 })];
                self.text(
                    cols(header, 1, header.width),
                    format!("{title}:"),
                    bold(p.title),
                );
                self.text(
                    right(header, width(&size) + 1),
                    size.replace(' ', "─"),
                    p.main,
                );
                let chart = take_top(&mut area, graph_h);
                let pct = format!("{:3.0}%", percent(value, s.mem_total));
                if graph_h == 1 {
                    self.graph(
                        cols(chart, 0, chart.width.saturating_sub(6)),
                        history,
                        100,
                        gradient,
                        false,
                    );
                    self.text(right(chart, 4), pct, p.main);
                } else {
                    self.graph(chart, history, 100, gradient, false);
                    self.text(chart, pct, p.graph_text);
                }
            } else {
                let line = take_top(&mut area, 1);
                let label_w = if line.width >= 25 { 5 } else { 1 };
                self.text(cols(line, 1, label_w), label, bold(p.title));
                let x = label_w + 2;
                let w = line.width.saturating_sub(x + width(&size) + 1);
                self.graph(cols(line, x, w), history, 100, gradient, false);
                self.text(right(line, width(&size)), size, p.title);
            }
        }
        self.separator(row(area, 0), false);
    }

    fn disk_rows(&mut self, mut area: Rect, d: &Dashboard) {
        let p = self.p;
        let s = &d.system;
        let big = area.width >= 25;
        let swap = (s.swap_total > 0).then_some(("swap", s.swap_used, s.swap_total, None));
        let mut disks = s.disks.iter().map(|disk| {
            let name = if disk.mount == "/" {
                "root"
            } else {
                disk.mount
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
            };
            (name, disk.used, disk.total, Some(disk))
        });
        let count = disks.len() + usize::from(swap.is_some());
        if count == 0 {
            self.text(area, " No disks", p.dim);
            return;
        }
        let activity = !d.io_mode && count * 2 + d.history.disk_busy.len() <= area.height as usize;
        let available = area.height as usize
            - if activity {
                d.history.disk_busy.len()
            } else {
                0
            };
        let free = count * 3 <= available;
        let gap = count * 4 <= available;
        for (name, used, total, io) in disks.next().into_iter().chain(swap).chain(disks) {
            if area.is_empty() {
                return;
            }
            let header = take_top(&mut area, 1);
            self.separator(header, true);
            let size = if area.is_empty() {
                format!("{}/{}", bytes(used), bytes(total))
            } else if big {
                human(total, false).replace(' ', "─")
            } else {
                bytes(total)
            };
            let room = header.width.saturating_sub(width(&size) + 2);
            self.text(cols(header, 0, room), name, bold(p.title));
            self.text(right(header, width(&size) + 1), size, p.title);
            if area.is_empty() {
                break;
            }
            if let Some(disk) = io.filter(|_| d.io_mode) {
                let line = take_top(&mut area, 1);
                let read = format!("R{}/s", bytes(disk.read_bps));
                let write = format!("W{}/s", bytes(disk.write_bps));
                self.text(cols(line, 0, line.width / 2), read, p.main);
                self.text(right(line, width(&write)), write, p.main);
            } else {
                if let Some(hist) = io
                    .filter(|_| activity)
                    .and_then(|disk| d.history.disk_busy.get(&disk.mount))
                {
                    let line = take_top(&mut area, 1);
                    self.text(line, " IO% ", p.main);
                    let graph = cols(line, 5, line.width - 6);
                    self.text(graph, "⣀".repeat(graph.width as usize), p.dim);
                    self.graph(graph, hist, 100, Gradient::Available, false);
                }
                for (label, value, gradient) in [
                    ("Used", used, Gradient::Used),
                    ("Free", total.saturating_sub(used), Gradient::Free),
                ]
                .into_iter()
                .take(if free { 2 } else { 1 })
                {
                    let line = take_top(&mut area, 1);
                    let pct = percent(value, total);
                    let (prefix, size, padding) = if big {
                        (format!(" {label}:{pct:3.0}% "), human(value, false), 9)
                    } else {
                        (format!("{} ", &label[..1]), bytes(value), 5)
                    };
                    let x = width(&prefix);
                    self.text(line, prefix, p.main);
                    self.meter(
                        cols(line, x, line.width.saturating_sub(x + padding)),
                        pct,
                        gradient,
                    );
                    self.text(right(line, width(&size)), size, p.main);
                }
            }
            if gap {
                take_top(&mut area, 1);
            }
        }
        self.separator(row(area, 0), true);
    }

    pub(super) fn network(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let inside = self.panel(a, "net", '3', p.net);
        if inside.is_empty() {
            return;
        }
        let net = d.system.networks.get(d.network);
        self.net_controls(a, d, net.map_or("", |n| &n.name), net.map_or("", |n| &n.ip));
        let Some(n) = net else {
            self.text(inside, " No network interface", p.dim);
            return;
        };
        let wide = a.width > 45;
        let mut inset = right(inside, if wide { 27 } else { 19 });
        let mut chart = cols(inside, 0, inside.width - inset.width);
        let mut stats = if inset.height >= 4 {
            let height = inset.height.min(9);
            inset.y += inset.height / 2 - height / 2;
            inset.height = height;
            let inner = self.panel(inset, "", '3', p.divider);
            self.text(cols(inset, 2, 10), "┐download┌", bold(p.title));
            self.text(
                cols(row(inset, height - 1), 2, 8),
                "┘upload└",
                bold(p.title),
            );
            inner
        } else {
            inset
        };
        let top = |series: &VecDeque<u64>| series.iter().copied().max().unwrap_or(0);
        let down = top(&d.history.down);
        let up = top(&d.history.up);
        let lines = (stats.height / 2).max(1);
        let first = chart.height / 2;
        for (upload, arrow, rate, total, history, peak, gradient) in [
            (
                false,
                "▼",
                n.down_bps,
                n.rx.saturating_sub(d.net_zero.0),
                &d.history.down,
                down,
                Gradient::Download,
            ),
            (
                true,
                "▲",
                n.up_bps,
                n.tx.saturating_sub(d.net_zero.1),
                &d.history.up,
                up,
                Gradient::Upload,
            ),
        ] {
            let max = if d.net_auto {
                (if d.net_sync { down.max(up) } else { peak }).max(10 * 1024)
            } else {
                100 * 131072
            };
            let graph = if upload {
                chart
            } else {
                take_top(&mut chart, first)
            };
            self.graph(graph, history, max, gradient, upload);
            let label = if upload {
                row(graph, graph.height.saturating_sub(1))
            } else {
                row(graph, 0)
            };
            self.text(label, bytes(max), p.graph_text);
            if upload && stats.height > lines {
                take_top(&mut stats, 1);
            }
            let speed = take_top(&mut stats, 1);
            self.text(speed, format!("{arrow} {}/s", human(rate, false)), p.main);
            if wide {
                let bits = format!("({}ps)", human(rate, true));
                self.text(right(speed, width(&bits)), bits, p.main);
            }
            if lines >= 3 {
                let line = take_top(&mut stats, 1);
                let bits = if wide {
                    format!("({}ps)", human(peak, true))
                } else {
                    format!("({}ps)", human(peak, true).replace(' ', ""))
                };
                self.text(line, format!("{arrow} Top:"), p.main);
                self.text(right(line, width(&bits)), bits, p.main);
            }
            if lines >= 2 {
                let line = take_top(&mut stats, 1);
                let value = human(total, false);
                self.text(line, format!("{arrow} Total:"), p.main);
                self.text(right(line, width(&value)), value, p.main);
            }
        }
    }

    fn net_controls(&mut self, a: Rect, d: &Dashboard, name: &str, ip: &str) {
        let p = self.p;
        let n = width(name).min(10).min(a.width.saturating_sub(23));
        let interface = right(a, n + 9);
        self.text(interface, "┐", p.net);
        self.button(cols(interface, 1, 3), "<b ", Action::Key('b'), p.hot);
        self.text(cols(interface, 4, n), name, p.title);
        self.button(right(interface, 5), " n>", Action::Key('n'), p.hot);
        self.text(right(interface, 2), "┌", p.net);
        let mut room = a.width.saturating_sub(n + 9);
        let mut bottom_x = 2;
        for (label, key, active) in [
            ("zero", 'z', true),
            ("auto", 'a', d.net_auto),
            ("sync", 'y', d.net_sync),
        ] {
            let bottom = room < 14;
            let slot = if bottom {
                let slot = cols(row(a, a.height - 1), bottom_x, 6);
                bottom_x += 6;
                slot
            } else {
                room -= 6;
                cols(a, room, 6)
            };
            self.badge(slot, label, key, p.net, bottom);
            if !active {
                self.text(cols(slot, 1, 4), label, p.dim);
            }
        }
        if !ip.is_empty() && width(ip) <= room.saturating_sub(10) {
            self.text(cols(a, 8, room - 8), format!("┐{ip}┌"), bold(p.title));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Disk, Network};
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn compact_panels_fit_swap_and_keep_long_interface_controls_clickable() {
        let mut d = Dashboard {
            show_disks: true,
            io_mode: true,
            ..Default::default()
        };
        d.system.mem_total = 8 << 30;
        d.system.swap_total = 1 << 30;
        d.system.disks.push(Disk {
            mount: "/".into(),
            read_bps: 1024,
            ..Default::default()
        });
        d.system.networks.push(Network {
            name: "long-interface".into(),
            ..Default::default()
        });
        let mut terminal = Terminal::new(TestBackend::new(36, 12)).unwrap();
        terminal
            .draw(|f| {
                let mut ui = Ui {
                    f,
                    hits: vec![],
                    p: Palette::new(true),
                };
                ui.memory(Rect::new(0, 0, 36, 5), &d);
                ui.network(Rect::new(0, 5, 36, 7), &d);
                d.targets = ui.hits;
            })
            .unwrap();
        let b = terminal.backend().buffer();
        let text = |a: Rect| -> String { (a.x..a.right()).map(|x| b[(x, a.y)].symbol()).collect() };
        assert!(text(Rect::new(19, 2, 16, 1)).contains("R1.0K/s"));
        assert!(text(Rect::new(19, 3, 16, 1)).contains("swap"));
        assert!(text(Rect::new(19, 3, 16, 1)).contains("0B/1.0G"));
        for key in ['d', 'i', 'b', 'n', 'z', 'a', 'y'] {
            let (target, _) = d
                .targets
                .iter()
                .find(|(_, action)| *action == Action::Key(key))
                .unwrap();
            assert!(text(*target).contains(key));
        }
    }
}
