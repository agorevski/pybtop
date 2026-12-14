use super::*;

// Keep at least a third of the panel for the history graphs. The meter box
// trades ten-dot core graphs for five-dot graphs, then compact percentages.
fn meter_box(a: Rect, cores: usize, gpus: u16, temps: bool) -> (Rect, u16) {
    let rows = a.height.saturating_sub(gpus + 5).max(1);
    let wanted = (cores + 1).div_ceil(rows as usize);
    let limit = a.width - a.width / 3;
    let t = u16::from(temps);
    let compact = 8 + 6 * t;
    let columns = wanted.min((limit / compact) as usize) as u16;
    let mut w = [21 + 12 * t, 15 + 6 * t]
        .into_iter()
        .find(|&size| size <= (limit - 1) / columns)
        .map_or(compact * columns + 1, |size| (size - 1) * columns + 1);
    if gpus > 0 {
        w = w.max(40);
    }
    let core_rows = cores.div_ceil(columns as usize);
    let h = (core_rows + 4 + gpus as usize).min((a.height - 2) as usize) as u16;
    let y = a.y + a.height.div_ceil(2) - h.div_ceil(2);
    (Rect::new(a.right() - w - 1, y, w, h), columns)
}

impl Ui<'_, '_> {
    pub(super) fn cpu(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let inside = if d.cpu_bottom {
            let inner = self.panel(a, "", '1', p.cpu);
            let title = cols(row(a, a.height - 1), 2, 6);
            self.badge(title, "¹cpu", '1', p.cpu, true);
            self.text(cols(title, 1, 1), "¹", bold(p.hot));
            self.text(cols(title, 2, 3), "cpu", bold(p.title));
            inner
        } else {
            self.panel(a, "cpu", '1', p.cpu)
        };
        self.cpu_header(a, d);
        let gpu_count = if d.show_gpu { d.gpus.len() } else { 0 };
        let gpus = gpu_count.min(a.height.saturating_sub(7) as usize) as u16;
        let s = &d.system;
        let (meter, columns) = meter_box(a, s.cores.len(), gpus, s.temp_c.is_some());
        self.cpu_meters(meter, d, columns, gpus);

        let mut chart = cols(inside, 0, inside.width - meter.width);
        let height = (chart.height - u16::from(gpus > 0)).div_ceil(2);
        self.graph(
            take_top(&mut chart, height),
            &d.history.cpu,
            100,
            Gradient::Cpu,
            false,
        );
        if gpus == 0 {
            self.graph(chart, &d.history.cpu, 100, Gradient::Cpu, true);
        } else {
            let mid = take_top(&mut chart, 1);
            self.text(Rect::new(a.x, mid.y, 1, 1), "├", p.cpu);
            self.text(mid, "─".repeat(mid.width as usize), p.divider);
            if mid.y > meter.y && mid.y + 1 < meter.bottom() {
                self.text(Rect::new(meter.x, mid.y, 1, 1), "┤", p.cpu);
            }
            let label = "total─▲▼─gpu-totals";
            self.text(
                cols(mid, mid.width.saturating_sub(width(label)) / 2, mid.width),
                label,
                p.main,
            );
            self.gpu_charts(chart, d);
        }
        let mut uptime = elapsed(s.uptime);
        if uptime.len() > 8 {
            uptime.truncate(uptime.len() - 3);
        }
        self.text(
            cols(row(inside, inside.height - 1), 1, chart.width - 1),
            format!("up {uptime}"),
            p.graph_text,
        );
    }

    fn cpu_header(&mut self, a: Rect, d: &Dashboard) {
        let p = self.p;
        let bottom = d.cpu_bottom;
        let bar = row(a, if bottom { a.height - 1 } else { 0 });
        self.badge(cols(bar, 10, 6), "menu", 'm', p.cpu, bottom);
        let preset = d.preset.map_or_else(|| "*".into(), |v| v.to_string());
        self.badge(
            cols(bar, 16, 15),
            &format!("preset {preset}"),
            'p',
            p.cpu,
            bottom,
        );
        let (left, right_edge) = if bottom {
            ("┘", "└")
        } else {
            ("┐", "┌")
        };
        let update = format!("{}ms", d.interval);
        let controls = right(bar, width(&update) + 8);
        self.text(controls, left, p.cpu);
        self.button(cols(controls, 1, 2), "- ", Action::Interval(false), p.hot);
        self.text(cols(controls, 3, width(&update)), update, p.title);
        self.button(right(controls, 5), " +", Action::Interval(true), p.hot);
        self.text(right(controls, 3), right_edge, p.cpu);

        let clock_w = width(&d.clock);
        let start = (bar.width / 2).saturating_sub(clock_w / 2).max(27);
        let end = controls.x - a.x;
        if let Some(battery) = &d.system.battery {
            let room = end.saturating_sub(start + clock_w + 2);
            let mut len = width(battery) + 2;
            let charge = battery
                .split_whitespace()
                .nth(1)
                .and_then(|s| s.strip_suffix('%')?.parse::<u16>().ok())
                .filter(|_| a.width >= 100 && room >= len + 11);
            if charge.is_some() {
                len += 11;
            }
            if room >= len {
                let bat = cols(bar, end - len, len);
                self.text(bat, "┤", p.cpu);
                self.text(cols(bat, 1, len - 2), battery, bold(p.title));
                if let Some(charge) = charge {
                    for i in 1..=10 {
                        let color = if charge >= i * 10 {
                            p.color(Gradient::Cpu, f64::from(100 - i * 10))
                        } else {
                            p.dim
                        };
                        self.text(cols(bat, len - 12 + i, 1), "■", color);
                    }
                }
                self.text(right(bat, 1), "├", p.cpu);
            }
        }
        if clock_w > 0 && start + clock_w + 2 <= end {
            let clock = cols(bar, start, clock_w + 2);
            self.text(clock, left, p.cpu);
            self.text(cols(clock, 1, clock_w), &d.clock, bold(p.title));
            self.text(right(clock, 1), right_edge, p.cpu);
        }
    }

    fn gpu_charts(&mut self, mut chart: Rect, d: &Dashboard) {
        let p = self.p;
        let n = d.gpus.len().min(chart.width.div_ceil(2) as usize) as u16;
        for (i, gpu) in d.gpus.iter().take(n as usize).enumerate() {
            let count = n - i as u16;
            let w = (chart.width + 1 - count).div_ceil(count);
            let col = cols(chart, 0, w);
            if let Some(values) = d.history.gpus.get(i) {
                self.graph(col, values, 100, Gradient::Cpu, true);
            }
            let label = if n == 1 && !gpu.name.is_empty() && width(&gpu.name) + 2 <= w {
                gpu.name.clone()
            } else if !gpu.name.is_empty() && width(&gpu.name) + 9 <= w {
                format!("GPU {i} {}", gpu.name)
            } else if w > 5 {
                format!("GPU {i}")
            } else {
                i.to_string()
            };
            self.text(
                cols(
                    row(col, (col.height - 1) / 2),
                    u16::from(w > 5),
                    w.saturating_sub(2).max(1),
                ),
                label,
                p.main,
            );
            if count > 1 {
                for y in 0..chart.height {
                    self.text(cols(row(chart, y), w, 1), "│", p.divider);
                }
                chart = cols(chart, w + 1, chart.width);
            }
        }
    }

    fn cpu_meters(&mut self, a: Rect, d: &Dashboard, columns: u16, gpus: u16) {
        let p = self.p;
        let s = &d.system;
        let mut body = self.panel(a, "", '1', p.divider);
        let mut title = cols(a, 2, a.width - 3);
        if s.freq_mhz > 0 {
            let hz = format!("{:.1} GHz", s.freq_mhz as f64 / 1000.0);
            let freq = right(title, width(&hz) + 2);
            self.text(freq, "┐", p.divider);
            self.text(cols(freq, 1, freq.width - 2), hz, bold(p.title));
            self.text(right(freq, 1), "┌", p.divider);
            title.width -= freq.width;
        }
        let name = if s.cpu_name.is_empty() {
            "CPU"
        } else {
            s.cpu_name
                .split(" @ ")
                .next()
                .unwrap_or(&s.cpu_name)
                .trim_end_matches(" CPU")
        };
        let len = width(name).min(title.width.saturating_sub(2));
        self.text(title, "┐", p.divider);
        self.text(cols(title, 1, len), name, bold(p.title));
        self.text(cols(title, len + 1, 1), "┌", p.divider);

        let mut total = take_top(&mut body, 1);
        if let Some(temp) = s.temp_c {
            self.text(right(total, 6), format!("{temp:4.0}°C"), p.main);
            total.width -= 6;
            if total.width >= 24 {
                let graph = right(total, 5);
                self.text(graph, "⣀⣀⣀⣀⣀", p.dim);
                self.graph(graph, &d.history.temp, 100, Gradient::Temp, false);
                total.width -= 6;
            }
        }
        self.text(total, "CPU ", bold(p.main));
        self.meter(cols(total, 4, total.width - 9), s.cpu, Gradient::Cpu);
        self.text(
            right(total, 5),
            format!("{:4.0}%", s.cpu),
            p.color(Gradient::Cpu, s.cpu),
        );

        let rows = body.height - gpus;
        let cores = take_top(&mut body, rows);
        self.core_grid(cores, d, columns);
        for i in 0..gpus {
            self.gpu_row(row(body, i), d, i as usize);
        }
        if gpus > 0 && d.gpus.len() > gpus as usize {
            self.text(
                cols(row(a, a.height - 1), 2, a.width - 4),
                format!(" +{} GPUs ", d.gpus.len() - gpus as usize),
                p.title,
            );
        }
    }

    fn core_grid(&mut self, a: Rect, d: &Dashboard, columns: u16) {
        let p = self.p;
        let values = &d.system.cores;
        let rows = values
            .len()
            .div_ceil(columns as usize)
            .min(a.height as usize)
            .max(1);
        let pitch = (a.width + 1) / columns;
        let capacity = rows * columns as usize - usize::from(rows == a.height as usize);
        for (i, &value) in values.iter().take(capacity).enumerate() {
            let column = (i / rows) as u16 * pitch;
            let line = row(a, (i % rows) as u16);
            let cell = cols(line, column, pitch - 1);
            if i + 1 == capacity && values.len() > capacity {
                self.text(cell, format!("+{} more", values.len() - i), p.dim);
                break;
            }
            self.text(cell, format!("C{i}"), bold(p.main));
            let graph_w = if cell.width >= 19 {
                10
            } else if cell.width >= 13 {
                5
            } else {
                0
            };
            let x = 4.min(cell.width - 4);
            if graph_w > 0 {
                let graph = cols(cell, x, graph_w);
                self.text(graph, "⣀⣀⣀⣀⣀⣀⣀⣀⣀⣀", p.dim);
                if let Some(hist) = d.history.cores.get(i) {
                    self.graph(graph, hist, 100, Gradient::Cpu, false);
                }
            }
            self.text(
                cols(cell, x + graph_w, 4),
                format!("{value:3.0}%"),
                p.color(Gradient::Cpu, value),
            );
            if i / rows + 1 < columns as usize {
                self.text(cols(line, column + cell.width, 1), "│", p.divider);
            }
        }
        let [one, five, fifteen] = d.system.load;
        let load = right(
            row(a, a.height - 1),
            if rows == a.height as usize {
                pitch - 1
            } else {
                a.width
            },
        );
        let text = if load.width >= 30 {
            format!("Load AVG:   {one:.2}   {five:.2}   {fifteen:.2}")
        } else if load.width >= 19 {
            format!("LAV: {one:.2} {five:.2} {fifteen:.2}")
        } else {
            format!("L {one:.0} {five:.0} {fifteen:.0}")
        };
        self.text(load, text, p.main);
    }

    fn gpu_row(&mut self, mut a: Rect, d: &Dashboard, i: usize) {
        let p = self.p;
        let gpu = &d.gpus[i];
        let label = if d.gpus.len() > 1 {
            format!("GPU{i}")
        } else {
            "GPU".into()
        };
        self.button(a, &label, Action::Key('5'), p.main);
        a = cols(a, width(&label) + 1, a.width);
        if let Some(watts) = gpu.power_w {
            let power = format!(" {watts:.1}W");
            self.text(right(a, width(&power)), &power, p.main);
            a.width = a.width.saturating_sub(width(&power));
        }
        if let Some(temp) = gpu.temp_c {
            let temp = format!(" {temp}°C");
            self.text(right(a, width(&temp)), &temp, p.main);
            a.width = a.width.saturating_sub(width(&temp));
        }
        if gpu.mem_total > 0 {
            let memory = format!(" {}/{}", bytes(gpu.mem_used), bytes(gpu.mem_total));
            self.text(
                right(a, width(&memory)),
                &memory,
                p.color(Gradient::Used, percent(gpu.mem_used, gpu.mem_total)),
            );
            a.width = a.width.saturating_sub(width(&memory));
        }
        if let Some(util) = gpu.utilization {
            let value = f64::from(util);
            self.meter(cols(a, 0, a.width.saturating_sub(5)), value, Gradient::Cpu);
            self.text(
                right(a, 4),
                format!("{util:3}%"),
                p.color(Gradient::Cpu, value),
            );
        } else {
            self.text(a, "N/A", p.dim);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Gpu;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn bottom_cpu_keeps_controls_and_both_gpu_rows_on_compact_screens() {
        let mut d = Dashboard {
            clock: "12:34:56".into(),
            interval: 2000,
            preset: Some(2),
            cpu_bottom: true,
            show_gpu: true,
            gpus: vec![
                Gpu {
                    utilization: Some(92),
                    mem_used: 2 << 30,
                    mem_total: 8 << 30,
                    temp_c: Some(73),
                    power_w: Some(95.5),
                    ..Default::default()
                },
                Gpu::default(),
            ],
            ..Default::default()
        };
        d.system.cores = vec![50.0; 32];
        d.system.temp_c = Some(54.0);
        d.history.gpus = vec![VecDeque::from([100, 100]), VecDeque::from([50, 50])];
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|f| {
                let mut ui = Ui {
                    f,
                    hits: vec![],
                    p: Palette::new(false),
                };
                ui.cpu(Rect::new(0, 14, 80, 10), &d);
                for action in [
                    Action::Key('m'),
                    Action::Key('p'),
                    Action::Interval(false),
                    Action::Interval(true),
                ] {
                    assert!(ui.hits.iter().any(|(r, hit)| *hit == action && r.y == 23));
                }
            })
            .unwrap();
        let buf = terminal.backend().buffer();
        let line = |y: u16| (0..80).map(|x| buf[(x, y)].symbol()).collect::<String>();
        let controls = line(23);
        assert!(controls.contains("┘¹cpu└") && controls.contains("┘preset 2└"));
        assert!(controls.contains("12:34:56") && controls.contains("- 2000ms +"));
        assert!(line(19).contains("gpu-totals"));
        let first = line(20);
        for metric in ["GPU0", "92%", "2.0G/8.0G", "73°C", "95.5W"] {
            assert!(first.contains(metric), "{first}");
        }
        assert!(line(21).contains("GPU1 N/A"));
    }
}
