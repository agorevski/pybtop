use crate::app::{App, Modal, OPTIONS};
use ratatui::{
    layout::Rect,
    style::{Color, Style, Stylize},
    text::Line,
    widgets::{Block, Clear, Paragraph, Wrap},
    Frame,
};

const HELP: &[(&str, &str)] = &[
    ("1 2 3 4 5", "Toggle CPU, memory, network, processes, GPUs"),
    ("p / P", "Next / previous layout preset"),
    ("Space / w", "Pause or resume (use w in tree view)"),
    ("+ / −", "Adjust sample interval by 100 ms outside tree"),
    ("d / i", "Show disks / toggle disk I/O"),
    ("b / n", "Previous / next interface"),
    ("a / y / z", "Auto scale / sync scales / zero totals"),
    ("↑ ↓ PgUp PgDn", "Move selection • Home / End jump to edges"),
    ("Enter", "Toggle process details"),
    ("← → / r", "Change sort / reverse • or click a heading"),
    ("e", "Toggle process tree • Space folds a branch"),
    ("c / %", "Per-core CPU / memory percentage"),
    ("f or /", "Find by PID, name, command or user"),
    ("Enter / Esc", "Apply / cancel search • Ctrl+U clears text"),
    ("Delete", "Clear applied filter"),
    ("t / k / s", "Terminate / kill / signal • y confirms"),
    ("m / o", "Menu / options"),
    ("q or Ctrl+C", "Quit"),
];

pub fn draw(f: &mut Frame, app: &mut App) {
    let Some(modal) = &app.modal else { return };
    let area = f.area();
    let d = &app.settings.d;
    let (title, width, lines, footer): (_, u16, Vec<Line>, _) = match modal {
        Modal::Help => (
            " Keyboard & mouse ",
            70,
            HELP.iter()
                .map(|(key, label)| {
                    Line::from(vec![format!("  {key:<17}").cyan().bold(), (*label).into()])
                })
                .collect(),
            " Any key closes help ",
        ),
        Modal::Menu => (
            " Menu ",
            36,
            ["Options", "Help", "Quit"]
                .into_iter()
                .map(|name| Line::from(format!("  {name}")))
                .collect(),
            " ↑ ↓  Enter open  Esc back ",
        ),
        Modal::Options => {
            let flags = [
                false,
                d.show_disks,
                d.io_mode,
                d.show_gpu,
                d.tree,
                d.reverse,
                d.per_core,
                d.mem_bytes,
                app.settings.hide_kernel,
                d.low_color,
            ];
            let lines = OPTIONS
                .iter()
                .enumerate()
                .map(|(i, (name, _))| {
                    let v = if i == 0 {
                        format!("{} ms", d.interval)
                    } else if flags[i] {
                        "On".to_owned()
                    } else {
                        "Off".to_owned()
                    };
                    Line::from(format!("  {name:<24} {v:>12}"))
                })
                .collect();
            (
                " Options ",
                46,
                lines,
                " ↑ ↓ select  ← → change  Esc close ",
            )
        }
        Modal::Signal { buf, .. } => (
            " Signal ",
            42,
            vec![format!("  Number (1–64): {buf}▏").into()],
            " Enter review  Esc cancel ",
        ),
        Modal::Confirm {
            pid, name, signal, ..
        } => (
            " Confirm ",
            66,
            vec![
                format!("  Send signal {signal} to PID {pid}?").into(),
                format!("  {name}").yellow().into(),
            ],
            " y confirm  Any other key cancels ",
        ),
    };
    let width = width.min(area.width);
    let height = (lines.len() as u16 + 2).min(area.height);
    let rect = Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    );
    app.modal_area = rect;
    f.render_widget(Clear, rect);
    let mut lines = lines;
    if matches!(modal, Modal::Options | Modal::Menu) {
        lines[app.choice] = lines[app.choice]
            .clone()
            .style(Style::default().bg(Color::Cyan).black().bold());
    }
    let block = Block::bordered()
        .title(title.bold())
        .title_bottom(footer)
        .border_style(Style::default().cyan());
    f.render_widget(
        Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false }),
        rect,
    );
}
