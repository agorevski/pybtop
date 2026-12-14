"""Dialog rendering on the minimum supported terminal."""

import pytest

from pybtop.defaults import DEFAULTS
from pybtop.render.ansi import Canvas
from pybtop.theme import Theme
from pybtop.ui import overlays as ov
from pybtop.ui.palette import Palette


def _rows(canvas):
    return ["".join(cell.char for cell in row) for row in canvas.cells]


@pytest.mark.parametrize("size", [(80, 24), (120, 40)])
def test_both_help_pages_show_every_line_and_navigation(size):
    canvas = Canvas(*size)
    pal = Palette.from_theme(Theme({}))
    pages = []
    for page in range(2):
        ov.draw_help(canvas, pal, page)
        rows = _rows(canvas)
        body = [row.split("│")[1].strip() for row in rows if "│" in row]
        assert body == ov.HELP_PAGES[page]
        footer = next(row for row in rows if "╰" in row)
        assert f"page {page + 1}/2" in footer and "╯" in footer
        assert "PgUp PgDn" in footer and "Esc" in footer
        pages.append("\n".join(body))
    assert "https://github.com/agorevski/pybtop" in pages[0]
    assert "click again to reverse" in pages[1]
    assert "program, command, PID or user" in pages[1]
    assert "Ctrl+U" in pages[1] and "Delete" in pages[1]


def test_options_keep_last_selection_clickable_and_wrap_descriptions():
    canvas = Canvas(80, 24)
    pal = Palette.from_theme(Theme({}))
    for selected, (label, _, _, _, description) in enumerate(ov.OPTIONS):
        targets = []
        ov.draw_options(canvas, pal, selected, DEFAULTS, lambda *args: targets.append(args))
        rows = _rows(canvas)
        name, row, col, _, width = targets[selected]
        assert name == f"option_{selected}"
        assert f"› {label}" in rows[row][col : col + width]
        assert canvas.cells[row][col].bg == pal.selected_bg
        notes = " ".join(row.split("│")[2].strip() for row in rows if "│" in row)
        assert " ".join(" ".join(description).split()) in " ".join(notes.split())
        assert any("change" in row and "Esc" in row and "╯" in row for row in rows)


def test_theme_details_show_long_value_and_correct_search_paths():
    canvas = Canvas(80, 24)
    theme = "a-long-custom-theme-name"
    ov.draw_options(canvas, Palette.from_theme(Theme({})), 0, {"color_theme": theme})
    screen = "\n".join(_rows(canvas))
    assert theme in screen
    assert "~/.config/pybtop/themes" in screen and "/usr/share/btop/themes" in screen
    assert "~/.config/pybtop/btop.conf" in screen


@pytest.mark.parametrize(
    "draw,args",
    [
        (ov.draw_help, (1,)),
        (ov.draw_options, (0, DEFAULTS)),
        (ov.draw_menu, (0, ov.MENU_ITEMS)),
        (ov.draw_prompt, ("Confirm", ["Send signal?"])),
    ],
)
def test_dialog_clears_dashboard_text_and_highlights_even_without_theme_background(draw, args):
    canvas = Canvas(80, 24)
    pal = Palette.from_theme(Theme({}), background=False)
    for row in range(canvas.height):
        canvas.put(row, 0, "#" * canvas.width, bg=(1, 2, 3))
    draw(canvas, pal, *args)
    rows = _rows(canvas)
    top = next(i for i, row in enumerate(rows) if "╭" in row)
    bottom = next(i for i, row in enumerate(rows) if "╰" in row)
    left, right = rows[top].index("╭"), rows[top].index("╮")
    for row in canvas.cells[top : bottom + 1]:
        assert row[left - 1].char == row[right + 1].char == "#"
        for cell in row[left : right + 1]:
            assert cell.char != "#"
            assert cell.bg in (None, pal.selected_bg)


def test_long_confirmation_keeps_the_pid_and_cancel_hint():
    canvas = Canvas(80, 24)
    message = "Send signal 12 to a-very-long-process (pid 1234567)?  y = yes, any other key = no"
    ov.draw_prompt(canvas, Palette.from_theme(Theme({})), "Confirm", [message])
    text = " ".join(row.split("│")[1] for row in _rows(canvas) if "│" in row)
    assert text.split() == message.split()
