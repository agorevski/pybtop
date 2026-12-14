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
    assert_eq!(last.y, 22);
    let cpu = target(&d, Action::Sort(Sort::Cpu));
    let b = terminal.backend().buffer();
    assert!((cpu.x..cpu.right()).any(|x| b[(x, cpu.y)].symbol() == "↓"));
    assert_eq!(target(&d, Action::Row(d.scroll)).y, cpu.y + 1);
    assert_eq!(b[(last.x, last.y)].bg, Color::Rgb(106, 47, 47));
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
    assert_eq!(t.backend().buffer()[cursor].symbol(), "λ");
    assert_eq!(t.backend().buffer()[(cursor.x - 1, cursor.y)].symbol(), "λ");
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
    assert_eq!(b[(51, 21)].symbol(), "⢸");
    assert_eq!(b[(50, 21)].symbol(), " ");
    assert!(!b.content.iter().any(|c| matches!(c.fg, Color::Rgb(..))));
    d.net_sync = true;
    let t = render(&mut d, 80, 24);
    let b = t.backend().buffer();
    assert_eq!(b[(51, 21)].symbol(), " ");
    assert_eq!(b[(51, 12)].symbol(), "⢹");
}

#[test]
fn reference_geometry_and_controls_at_120_by_40() {
    let mut d = Dashboard {
        panels: [true; 4],
        show_disks: true,
        show_gpu: true,
        gpus: (0..4).map(|_| Gpu::default()).collect(),
        clock: "12:34:56".into(),
        interval: 2000,
        ..Default::default()
    };
    d.system.cores = vec![15.0; 16];
    d.system.networks.push(Network::default());
    let t = render(&mut d, 120, 40);
    let b = t.backend().buffer();
    let line = |y: u16| (0..120).map(|x| b[(x, y)].symbol()).collect::<String>();
    assert!(line(0).starts_with("╭─┐¹cpu┌──┐menu┌┐preset *┌"));
    assert!(line(0).ends_with("┐- 2000ms +┌─╮"));
    assert!(line(17).starts_with("╭─┐²mem┌"));
    assert!(line(17).contains("╮╭─┐⁴proc┌"));
    assert!(line(28).starts_with("╭─┐³net┌"));
    assert!(line(39).ends_with('╯'));
    assert_eq!(target(&d, Action::Key('m')).x, 11);
    assert_eq!(target(&d, Action::Key('p')).x, 17);
    assert_eq!(target(&d, Action::Interval(true)).y, 0);
    assert_eq!(target(&d, Action::Key('d')).y, 17);
    assert_eq!(target(&d, Action::Key('n')).y, 28);
}

#[test]
fn panels_reflow_without_overlaps_or_gaps() {
    let area = Rect::new(0, 0, 80, 24);
    let mut d = Dashboard {
        gpus: (0..12).map(|_| Gpu::default()).collect(),
        show_gpu: true,
        ..Default::default()
    };
    for mask in 1..16 {
        d.panels = std::array::from_fn(|i| mask & (1 << i) != 0);
        for flags in 0..8 {
            d.cpu_bottom = flags & 1 != 0;
            d.proc_left = flags & 2 != 0;
            d.mem_below_net = flags & 4 != 0;
            let boxes = layout(area, &d);
            assert_eq!(boxes.into_iter().map(Rect::area).sum::<u32>(), area.area());
            for (i, rect) in boxes.iter().enumerate() {
                assert_eq!(!rect.is_empty(), d.panels[i]);
                assert_eq!(rect.intersection(area), *rect);
                assert!(boxes[..i]
                    .iter()
                    .all(|other| rect.intersection(*other).is_empty()));
            }
            render(&mut d, area.width, area.height);
        }
    }
}
