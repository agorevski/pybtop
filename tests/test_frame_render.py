"""Full and incremental ANSI output."""

from pybtop.render.ansi import RESET, Ansi16, Canvas, FrameRenderer, move
from pybtop.ui.pen import Pen


def test_frame_renderer_skips_equal_rows_and_clears_removed_text():
    renderer = FrameRenderer()
    canvas = Canvas(4, 2)
    canvas.put(0, 0, "CPU")
    canvas.put(1, 0, "100%")
    full = "\x1b[H" + move(1, 1) + RESET + "CPU " + RESET + move(2, 1) + RESET + "100%" + RESET
    assert renderer.render(canvas) == full
    assert renderer.render(canvas) == ""
    assert canvas.render() == full

    fresh = Canvas(4, 2)
    fresh.put(0, 0, "CPU")
    assert renderer.render(fresh) == move(2, 1) + RESET + "    " + RESET
    assert renderer.render(fresh) == ""


def test_reused_canvas_repaints_style_only_changes():
    renderer = FrameRenderer()
    canvas = Canvas(2, 2)
    canvas.put(1, 0, "xy", fg=Ansi16(1))
    renderer.render(canvas)
    canvas.fill_rect(1, 0, 1, 2, Ansi16(4))
    assert renderer.render(canvas) == move(2, 1) + RESET + "\x1b[31m\x1b[44mxy" + RESET
    canvas.put(1, 0, "xy", fg=Ansi16(1), bold=True)
    assert renderer.render(canvas) == move(2, 1) + RESET + "\x1b[1m\x1b[31m\x1b[44mxy" + RESET


def test_resize_and_color_depth_force_full_frames():
    renderer = FrameRenderer()
    for width, height in [(4, 2), (4, 3), (2, 3)]:
        canvas = Canvas(width, height)
        canvas.put(0, 0, "x", fg=(255, 0, 0))
        assert renderer.render(canvas) == canvas.render()
    low = renderer.render(canvas, low_color=True)
    assert low == canvas.render(low_color=True)
    assert "\x1b[38;5;196m" in low
    assert renderer.render(canvas, low_color=True) == ""
    assert "\x1b[38;2;255;0;0m" in renderer.render(canvas)


def test_clipped_writes_preserve_background_and_advance_pen():
    canvas = Canvas(3, 1)
    canvas.fill_rect(0, 0, 1, 3, Ansi16(2))
    canvas.put(0, -1, "ABC")
    pen = Pen(canvas)
    pen.to(1, 3)
    pen.write("\x1b[2J")
    assert pen.x == 7
    assert canvas.render() == "\x1b[H" + move(1, 1) + RESET + "\x1b[42mBC?" + RESET
