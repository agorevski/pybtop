mod cpu;
mod graph;
mod palette;
mod proc;
mod side;

use crate::model::{Action, Dashboard, Sort};
use palette::Gradient;
pub(crate) use palette::Palette;
use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    widgets::{Block, BorderType},
    Frame,
};
use std::collections::VecDeque;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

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

// Top, memory, network, process boxes. Reserve enough rows for the lower
// controls even on hosts with more GPUs than the terminal can show.
fn layout(area: Rect, d: &Dashboard) -> [Rect; 4] {
    let [cpu, mem, net, proc] = d.panels;
    let mut body = area;
    let mut boxes = [Rect::default(); 4];
    let third = (u32::from(area.height) * 32).div_ceil(100) as u16;
    let net_h = if mem && net {
        area.height - (u32::from(area.height) * 68).div_ceil(100) as u16
    } else {
        0
    };
    if cpu {
        let gpu = if d.show_gpu {
            d.gpus.len().min(usize::from(area.height)) as u16
        } else {
            0
        };
        let min_lower = if mem && net { net_h + 5 } else { 0 }.max(if proc { 12 } else { 6 });
        let height = if mem || net || proc {
            third
                .max(8)
                .saturating_add(gpu)
                .min(area.height - min_lower)
        } else {
            area.height
        };
        if d.cpu_bottom {
            body.height -= height;
            boxes[0] = Rect::new(body.x, body.bottom(), body.width, height);
        } else {
            boxes[0] = take_top(&mut body, height);
        }
    }
    if proc {
        let side = if mem || net {
            ((u32::from(area.width) * 45 + 50) / 100) as u16
        } else {
            0
        };
        let proc_w = area.width - side;
        if d.proc_left {
            boxes[3] = cols(body, 0, proc_w);
            body = right(body, side);
        } else {
            boxes[3] = right(body, proc_w);
            body.width = side;
        }
    }
    if mem && net {
        if d.mem_below_net {
            boxes[2] = take_top(&mut body, net_h);
            boxes[1] = body;
        } else {
            let mem_h = body.height - net_h;
            boxes[1] = take_top(&mut body, mem_h);
            boxes[2] = body;
        }
    } else if mem {
        boxes[1] = body;
    } else if net {
        boxes[2] = body;
    }
    boxes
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

    fn badge(&mut self, a: Rect, label: &str, key: char, border: Color, bottom: bool) {
        let w = width(label);
        if a.is_empty() || a.width < w + 2 {
            return;
        }
        let edge = row(a, 0);
        let (left, right) = if bottom {
            ("┘", "└")
        } else {
            ("┐", "┌")
        };
        let inside = cols(edge, 1, w);
        self.text(edge, left, border);
        self.text(inside, label, self.p.title);
        if let Some(i) = label.find(key) {
            self.text(
                cols(inside, width(&label[..i]), w),
                key.to_string(),
                bold(self.p.hot),
            );
        }
        self.text(cols(edge, w + 1, 1), right, border);
        self.hits.push((inside, Action::Key(key)));
    }

    fn panel(&mut self, a: Rect, label: &str, key: char, color: Color) -> Rect {
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(color);
        let inner = block.inner(a);
        self.f.render_widget(block, a);
        if !label.is_empty() {
            let digit = match key {
                '1' => "¹",
                '2' => "²",
                '3' => "³",
                '4' => "⁴",
                _ => "",
            };
            let edge = cols(row(a, 0), 2, a.width.saturating_sub(3));
            self.badge(edge, &format!("{digit}{label}"), key, color, false);
            self.text(cols(edge, 1, 1), digit, bold(self.p.hot));
            self.text(
                cols(edge, 1 + width(digit), width(label)),
                label,
                bold(self.p.title),
            );
        }
        inner
    }

    fn dashboard(&mut self, d: &mut Dashboard) {
        let area = self.f.area();
        self.f
            .buffer_mut()
            .set_style(area, Style::default().fg(self.p.main).bg(Color::Black));
        if area.width < 80 || area.height < 24 {
            self.text(
                row(area, area.height / 2),
                "Resize to 80×24 or larger  ·  q quit",
                self.p.title,
            );
            return;
        }
        let [cpu, mem, net, proc] = layout(area, d);
        if !cpu.is_empty() {
            self.cpu(cpu, d);
        }
        if !mem.is_empty() {
            self.memory(mem, d);
        }
        if !net.is_empty() {
            self.network(net, d);
        }
        if !proc.is_empty() {
            self.processes(proc, d);
        }
        if !d.panels.iter().any(|&on| on) {
            let menu = cols(row(area, area.height / 2), area.width / 2 - 29, 58);
            self.text(
                menu,
                "No boxes shown!  1 cpu   2 mem   3 net   4 proc   ? help",
                self.p.title,
            );
        }
        if !d.status.is_empty() {
            self.text(
                cols(row(area, area.height - 1), 1, area.width - 2),
                &d.status,
                bold(self.p.title).bg(self.p.selected_bg),
            );
        } else if d.paused && !d.editing {
            let hint = " PAUSED · w resume ";
            let spot = cols(row(area, 0), area.width / 2 - width(hint) / 2, width(hint));
            self.text(spot, hint, bold(self.p.selected_fg).bg(self.p.selected_bg));
            self.hits.insert(0, (spot, Action::Key('w')));
        }
    }
}

#[cfg(test)]
mod tests;
