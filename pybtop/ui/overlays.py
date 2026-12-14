"""Overlay screens: help, options, menu, prompts, and the size warning."""

from __future__ import annotations

from textwrap import wrap
from typing import Callable

from ..render.ansi import Canvas
from ..theme import SYSTEM_THEME_DIR
from .draw import draw_box, draw_title_buttons, text
from .palette import Palette

# Receives (key, row, col, height, width) in 0-based canvas cells for each clickable region.
MouseHook = Callable[[str, int, int, int, int], None]

BOX_W = 78
MENU_ITEMS = ["Options", "Help", "Quit"]

HELP_PAGE_1 = [
    "Dashboard",
    "h, ?, F1          Toggle help",
    "o, F2             Toggle options",
    "Esc, m            Toggle the main menu",
    "q, Ctrl+C         Quit pybtop",
    "Ctrl+Z            Suspend (resume with fg)",
    "p, P              Next / previous preset",
    "1, 2, 3, 4, 5     Toggle CPU, memory, network, processes or GPU",
    "+, -              Adjust update interval by 100 ms outside tree view",
    "",
    "Disks and network",
    "d, i              Toggle disks in memory / disk I/O mode",
    "b, n              Previous / next network interface",
    "a, y              Toggle automatic / synchronized network scaling",
    "z                 Reset network totals",
    "",
    "Mouse",
    "Click             Activate a button or select a row; click again to open",
    "Wheel             Scroll processes, move in menus or page through help",
    "Project           https://github.com/agorevski/pybtop",
]

HELP_PAGE_2 = [
    "Processes",
    "Up, Down          Select the previous / next process",
    "PgUp, PgDn        Move one page up / down",
    "Home, End         Select the first / last process",
    "Enter             Show or hide details for the selected process",
    "Left, Right       Previous / next sort column",
    "Click header      Sort by column; click again to reverse",
    "r                 Reverse sort order",
    "e                 Toggle tree view",
    "Space, +, -       Toggle, expand or collapse the selected tree branch",
    "c, %              Toggle per-core CPU / memory as a percentage",
    "t, k              Terminate (SIGTERM) / kill (SIGKILL); y confirms",
    "s                 Enter a signal number, then Enter and y to confirm",
    "",
    "Live filter",
    "f, /              Filter as you type by program, command, PID or user",
    "Left, Right       Move cursor; Backspace / Delete edit text",
    "Ctrl+U            Clear the text while typing",
    "Enter, Esc        Apply the filter / cancel edits",
    "Delete            Clear the applied filter",
]

HELP_PAGES = [HELP_PAGE_1, HELP_PAGE_2]


def _frame(canvas: Canvas, row: int, col: int, height: int, width: int, pal: Palette, title: str, footer: str) -> None:
    # fill_rect resets backgrounds (including to terminal default), but preserves glyphs.
    canvas.fill_rect(row, col, height, width, pal.bg)
    for r in range(row, row + height):
        canvas.put(r, col, " " * width)
    draw_box(canvas, row, col, height, width, pal.box("cpu"), True)
    draw_title_buttons(canvas, row, col, width, pal.box("cpu"), [(title, pal.title, True)], start=2)
    if footer:
        canvas.put(row + height - 1, col + 2, f" {footer} ", fg=pal.title, bold=True)


def center(width: int, screen: int, size: int) -> int:
    return max(0, (screen - size) // 2)


def draw_help(canvas: Canvas, pal: Palette, page: int) -> None:
    page = max(0, min(page, len(HELP_PAGES) - 1))
    height = max(map(len, HELP_PAGES)) + 2
    width = BOX_W
    row = center(width, canvas.height, height)
    col = center(width, canvas.width, width)
    footer = f"page {page + 1}/{len(HELP_PAGES)}  ↑ ↓ / ← → / PgUp PgDn / wheel: navigate  Esc or q: close"
    _frame(canvas, row, col, height, width, pal, "help", footer)
    key_width = 18
    for i, line in enumerate(HELP_PAGES[page]):
        text(canvas, row + 1 + i, col + 2, line[:key_width], pal.title, bold=True)
        text(canvas, row + 1 + i, col + 2 + key_width, line[key_width:], pal.main_fg)


# Options shown in the overlay. Each entry: (label, config key, kind, choices, description).
OPTIONS = [
    ("Color theme", "color_theme", "theme", None,
     ["Choose Default, TTY (16 colors) or an installed theme.", "",
      "User themes override system themes:", "$XDG_CONFIG_HOME/pybtop/themes",
      "(default: ~/.config/pybtop/themes)", SYSTEM_THEME_DIR]),
    ("Theme background", "theme_background", "bool", None,
     ["Use the theme background. Turn this off to keep your terminal background."]),
    ("Truecolor", "truecolor", "bool", None,
     ["Use 24-bit colors instead of the 256-color palette."]),
    ("Force tty", "force_tty", "bool", None,
     ["Force the 16-color TTY theme and TTY graph symbols."]),
    ("Vim keys", "vim_keys", "bool", None,
     ["Save the Vim navigation preference. pybtop uses arrow keys."]),
    ("Rounded corners", "rounded_corners", "bool", None,
     ["Round the corners of dashboard panels."]),
    ("Graph symbol", "graph_symbol", "choice", ["braille", "block", "tty"],
     ["Set the default symbols for graphs."]),
    ("Update ms", "update_ms", "int", None,
     ["Set the refresh interval in milliseconds. Each step changes it by 100 ms."]),
    ("Base 10 sizes", "base_10_sizes", "bool", None,
     ["Save the preference for decimal units (1 KB = 1000 bytes) instead of binary (1 KiB = 1024 bytes)."]),
    ("Background update", "background_update", "bool", None,
     ["Keep collecting data while a menu is open. Turn off to pause sampling until you close it."]),
    ("Show disks", "show_disks", "bool", None,
     ["Show disk usage in the memory panel."]),
    ("Mem graphs", "mem_graphs", "bool", None,
     ["Show graphs instead of meters for memory values."]),
    ("Show swap", "show_swap", "bool", None,
     ["Show swap usage when swap is available."]),
    ("Process tree", "proc_tree", "bool", None,
     ["Group processes under their parents. Use Space to fold or unfold a branch."]),
    ("Reverse sorting", "proc_reversed", "bool", None,
     ["Reverse the order of the process list."]),
    ("Process per core", "proc_per_core", "bool", None,
     ["Measure process CPU usage against one core instead of total CPU capacity."]),
]


def draw_options(canvas: Canvas, pal: Palette, selected: int, values: dict, mouse: MouseHook | None = None) -> None:
    width = BOX_W
    height = len(OPTIONS) + 4
    row = center(width, canvas.height, height)
    col = center(width, canvas.width, width)
    footer = "↑ ↓ / wheel: select  ← → / Enter / Space: change  Esc or q: close"
    _frame(canvas, row, col, height, width, pal, "options", footer)
    value_width = 14
    left_w = 2 + 18 + value_width
    desc_col = col + left_w + 3
    desc_width = width - left_w - 5
    text(canvas, row + 1, col + 3, "Setting", pal.title, bold=True)
    text(canvas, row + 1, col + left_w - 4, "Value", pal.title, bold=True)
    for r in range(row + 1, row + height - 1):
        text(canvas, r, desc_col - 2, "│", pal.box("cpu"))
    for idx, (label, key, _, _, desc) in enumerate(OPTIONS):
        r = row + 2 + idx
        value = _option_value(values.get(key))
        mark = "›" if idx == selected else " "
        short_value = value if len(value) <= value_width else value[: value_width - 1] + "…"
        line = f"{mark} {label:<18}{short_value:>{value_width}}"
        fg = pal.selected_fg if idx == selected else pal.main_fg
        bg = pal.selected_bg if idx == selected else None
        if mouse is not None:
            mouse(f"option_{idx}", r, col + 1, 1, left_w)
        canvas.put(r, col + 1, line, fg=fg, bg=bg)
        if idx == selected:
            text(canvas, row + 1, desc_col, f"Description: {label}", pal.title, bold=True)
            notes = [part for paragraph in desc for part in wrap(paragraph, desc_width) or [""]]
            if short_value != value:
                notes.extend(wrap(f"Current: {value}", desc_width))
            for j, note in enumerate(notes[: height - 4]):
                text(canvas, row + 2 + j, desc_col, note, pal.main_fg)
    text(canvas, row + height - 2, desc_col, "Default: ~/.config/pybtop/btop.conf", pal.main_fg)
    if mouse is not None:  # last, so the option rows win over the frame where they overlap
        mouse("frame", row, col, height, width)


def _option_value(value: object) -> str:
    if isinstance(value, bool):
        return "True" if value else "False"
    return str(value)


def draw_menu(canvas: Canvas, pal: Palette, selected: int, items: list[str], mouse: MouseHook | None = None) -> None:
    width = 42
    height = len(items) + 4
    row = center(width, canvas.height, height)
    col = center(width, canvas.width, width)
    _frame(canvas, row, col, height, width, pal, "menu", "↑ ↓ select  Enter open  Esc close")
    for i, item in enumerate(items):
        selected_row = i == selected
        r = row + 2 + i
        if mouse is not None:
            mouse(f"button_{i}", r, col + 1, 1, width - 2)
        if selected_row:
            canvas.fill_rect(r, col + 1, 1, width - 2, pal.selected_bg)
        text(canvas, r, col + 2, item.ljust(width - 4), pal.selected_fg if selected_row else pal.main_fg)


def draw_prompt(canvas: Canvas, pal: Palette, title: str, lines: list[str]) -> None:
    width = max(map(len, [title, *lines])) + 6
    width = min(max(width, 40), canvas.width - 2)
    lines = [part for line in lines for part in wrap(line, max(1, width - 4)) or [""]]
    lines = lines[-max(1, canvas.height - 4):]
    height = len(lines) + 4
    row = center(width, canvas.height, height)
    col = center(width, canvas.width, width)
    _frame(canvas, row, col, height, width, pal, title, "")
    for i, line in enumerate(lines):
        text(canvas, row + 2 + i, col + 2, line, pal.main_fg)


def draw_too_small(canvas: Canvas, pal: Palette, width: int, height: int, need_w: int, need_h: int) -> None:
    lines = [
        "Terminal size too small:",
        f"  Width = {width} Height = {height}",
        "",
        "Needed for current config:",
        f"  Width = {need_w} Height = {need_h}",
    ]
    top = max(0, (canvas.height - len(lines)) // 2)
    for i, line in enumerate(lines):
        col = max(0, (canvas.width - len(line)) // 2)
        text(canvas, top + i, col, line, pal.main_fg)
