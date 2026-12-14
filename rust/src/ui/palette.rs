use ratatui::style::Color;

#[derive(Clone, Copy)]
pub(super) enum Gradient {
    Cpu,
    Temp,
    Used,
    Available,
    Cached,
    Free,
    Download,
    Upload,
    Process,
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    low: bool,
    pub cpu: Color,
    pub mem: Color,
    pub net: Color,
    pub proc: Color,
    pub main: Color,
    pub title: Color,
    pub hot: Color,
    pub dim: Color,
    pub graph_text: Color,
    pub divider: Color,
    pub selected_bg: Color,
    pub selected_fg: Color,
    pub misc: Color,
}

impl Palette {
    pub fn new(low: bool) -> Self {
        use Color::*;
        let color = |basic, rgb| if low { basic } else { Color::from_u32(rgb) };
        Self {
            low,
            cpu: color(Green, 0x556d59),
            mem: color(Yellow, 0x6c6c4b),
            net: color(Magenta, 0x5c588d),
            proc: color(Red, 0x805252),
            main: color(Gray, 0xcccccc),
            title: color(White, 0xeeeeee),
            hot: color(LightRed, 0xb54040),
            dim: color(DarkGray, 0x404040),
            graph_text: color(DarkGray, 0x606060),
            divider: color(DarkGray, 0x303030),
            selected_bg: color(Red, 0x6a2f2f),
            selected_fg: color(White, 0xeeeeee),
            misc: color(LightGreen, 0x0de756),
        }
    }

    pub(super) fn color(self, gradient: Gradient, percent: f64) -> Color {
        use Color::*;
        use Gradient::*;
        let pct = percent.clamp(0.0, 100.0);
        if self.low {
            let step = |a, b| if pct <= 50.0 { a } else { b };
            let three = |a, b, c| {
                if pct <= 33.0 {
                    a
                } else if pct <= 66.0 {
                    b
                } else {
                    c
                }
            };
            return match gradient {
                Cpu => three(LightGreen, LightYellow, LightRed),
                Temp => three(LightBlue, LightCyan, LightMagenta),
                Used => step(Red, LightRed),
                Available => step(Yellow, LightYellow),
                Cached => step(Cyan, LightCyan),
                Free => step(Green, LightGreen),
                Download => step(Blue, LightBlue),
                Upload => step(Magenta, LightMagenta),
                Process => three(Green, Yellow, Red),
            };
        }
        // Same three stops as the Python Default theme.
        let [start, mid, end]: [u32; 3] = match gradient {
            Cpu => [0x77ca9b, 0xcbc06c, 0xdc4c4c],
            Temp => [0x4897d4, 0x5474e8, 0xff40b6],
            Used => [0x592b26, 0xd9626d, 0xff4769],
            Available => [0x4e3f0e, 0xffd77a, 0xffb814],
            Cached => [0x163350, 0x74e6fc, 0x26c5ff],
            Free => [0x384f21, 0xb5e685, 0xdcff85],
            Download => [0x291f75, 0x4f43a3, 0xb0a9de],
            Upload => [0x620665, 0x7d4180, 0xdcafde],
            Process => [0x80d0a3, 0xdcd179, 0xd45454],
        };
        let (a, b, t) = if pct <= 50.0 {
            (start, mid, pct / 50.0)
        } else {
            (mid, end, (pct - 50.0) / 50.0)
        };
        let channel = |shift: u32| {
            let x = f64::from((a >> shift) & 255);
            let y = f64::from((b >> shift) & 255);
            (x + (y - x) * t).round() as u8
        };
        Rgb(channel(16), channel(8), channel(0))
    }
}
