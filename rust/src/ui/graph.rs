use super::*;

// Cumulative braille dots in each half-cell, starting at the graph baseline.
const UP: ([u8; 5], [u8; 5]) = ([0, 0x40, 0x44, 0x46, 0x47], [0, 0x80, 0xa0, 0xb0, 0xb8]);
const DOWN: ([u8; 5], [u8; 5]) = ([0, 0x01, 0x03, 0x07, 0x47], [0, 0x08, 0x18, 0x38, 0xb8]);

fn level(value: f64, low: f64, high: f64, bias: f64, minimum: usize) -> usize {
    if value >= high {
        4
    } else if value <= low {
        minimum
    } else {
        (((value - low) * 4.0 / (high - low) + bias).round() as usize).clamp(minimum, 4)
    }
}

impl Ui<'_, '_> {
    pub(super) fn graph(
        &mut self,
        a: Rect,
        series: &VecDeque<u64>,
        max: u64,
        gradient: Gradient,
        invert: bool,
    ) {
        self.graph_samples(a, series.iter().rev().copied(), max, gradient, invert);
    }

    pub(super) fn graph_samples(
        &mut self,
        a: Rect,
        newest_first: impl Iterator<Item = u64>,
        max: u64,
        gradient: Gradient,
        invert: bool,
    ) {
        let visible = a.intersection(self.f.area());
        if visible.is_empty() {
            return;
        }
        let (left_dots, right_dots) = if invert { DOWN } else { UP };
        let bias = if a.height == 1 { 0.3 } else { 0.1 };
        let boundary = |n: u16| (100.0 * f64::from(n) / f64::from(a.height)).round();
        let mut samples = newest_first.skip(2 * usize::from(a.right() - visible.right()));
        for x in (visible.x..visible.right()).rev() {
            let Some(newer) = samples.next() else {
                break;
            };
            let older = samples.next().unwrap_or(0);
            let left = percent(older.min(max), max);
            let right = percent(newer.min(max), max);
            let color = self.p.color(gradient, left.max(right));
            for y in visible.y..visible.bottom() {
                let row = if invert { y - a.y } else { a.bottom() - 1 - y };
                let low = boundary(row);
                let high = boundary(row + 1);
                let minimum = usize::from(row == 0);
                let dots = left_dots[level(left, low, high, bias, minimum)]
                    | right_dots[level(right, low, high, bias, minimum)];
                if dots != 0 {
                    let glyph = char::from_u32(0x2800 + u32::from(dots)).unwrap();
                    self.f.buffer_mut()[(x, y)].set_char(glyph).set_fg(color);
                }
            }
        }
    }

    pub(super) fn meter(&mut self, a: Rect, value: f64, gradient: Gradient) {
        let visible = row(a, 0).intersection(self.f.area());
        if visible.is_empty() {
            return;
        }
        let value = value.clamp(0.0, 100.0);
        for x in visible.x..visible.right() {
            let threshold = (100.0 * f64::from(x - a.x + 1) / f64::from(a.width)).round();
            let color = if value >= threshold {
                self.p.color(gradient, threshold)
            } else {
                self.p.dim
            };
            self.f.buffer_mut()[(x, a.y)].set_char('■').set_fg(color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{backend::TestBackend, Terminal};

    #[test]
    fn odd_history_is_right_aligned_and_mirrored_within_and_across_rows() {
        let mut terminal = Terminal::new(TestBackend::new(3, 4)).unwrap();
        terminal
            .draw(|f| {
                let mut ui = Ui {
                    f,
                    hits: vec![],
                    p: Palette::new(true),
                };
                let history = VecDeque::from([200, 100, 0]);
                ui.graph(Rect::new(0, 0, 3, 2), &history, 200, Gradient::Cpu, false);
                ui.graph(Rect::new(0, 2, 3, 2), &history, 200, Gradient::Cpu, true);
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        for (y, expected) in [" ⢸ ", " ⣸⣇", " ⢹⡏", " ⢸ "].iter().enumerate() {
            let line: String = (0..3).map(|x| buffer[(x, y as u16)].symbol()).collect();
            assert_eq!(line, *expected);
        }
        assert!(!buffer
            .content
            .iter()
            .any(|cell| matches!(cell.fg, Color::Rgb(..))));
    }

    #[test]
    fn clipped_graph_keeps_sample_positions_and_meter_uses_rounded_thresholds() {
        let mut terminal = Terminal::new(TestBackend::new(3, 2)).unwrap();
        let p = Palette::new(false);
        terminal
            .draw(|f| {
                let mut ui = Ui { f, hits: vec![], p };
                let history = VecDeque::from([99, 0, 0, 5, 30, 60, 100, 0, 0]);
                ui.graph(Rect::new(0, 0, 4, 1), &history, 100, Gradient::Cpu, false);
                ui.meter(Rect::new(0, 1, 3, 1), 66.9, Gradient::Cpu);
            })
            .unwrap();
        let b = terminal.backend().buffer();
        assert_eq!(b[(0, 0)].symbol(), "⣀");
        assert_eq!(b[(1, 0)].symbol(), "⣠");
        assert_eq!(b[(2, 0)].symbol(), "⣾");
        assert_eq!(b[(1, 0)].fg, p.color(Gradient::Cpu, 30.0));
        for x in 0..3 {
            assert_eq!(b[(x, 1)].symbol(), "■");
        }
        assert_eq!(b[(0, 1)].fg, p.color(Gradient::Cpu, 33.0));
        assert_eq!(b[(1, 1)].fg, p.dim);
        assert_eq!(b[(2, 1)].fg, p.dim);
    }
}
