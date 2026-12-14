"""Process column labels, alignment and clickable regions."""

from collections import deque

import pytest

from pybtop.app import App, CliOptions, DetailView
from pybtop.collectors.processes import ProcessInfo
from pybtop.config import Config
from pybtop.defaults import DEFAULTS
from pybtop.keys import MouseEvent
from pybtop.render.ansi import Canvas
from pybtop.ui.btop_boxes import DETAIL_ROWS, draw_proc
from pybtop.ui.pen import Pen


@pytest.fixture
def app(monkeypatch):
    monkeypatch.setattr(App, "sample", lambda self: None)
    app = App(Config(DEFAULTS), CliOptions(), "")
    app.procs = [
        ProcessInfo(1234, 0, "worker", "S", 9876, 0, 0, 0, 1024**2, command="run", user="alice", cpu_percent=12.3)
    ]
    return app


def draw(app, width=90):
    canvas = Canvas(width + 8, 24)
    draw_proc(app, Pen(canvas), width, 20, x=5, y=3)
    return ["".join(cell.char for cell in row) for row in canvas.cells]


@pytest.mark.parametrize("width", [44, 55, 56, 74, 75, 90])
def test_headers_target_visible_columns_and_align_with_values(app, width):
    header, row = draw(app, width)[3:5]
    assert header[4] == header[4 + width - 1] == "│"
    columns = {
        "pid": ("Pid:", "1234"),
        "program": ("Prog", "worker"),
        "user": ("User:", "alice"),
        "memory": ("MemB", "1.0M"),
        "cpu direct": ("Cpu%", "12.3"),
    }
    if width > 55:
        columns["arguments"] = ("Command:", "run")
    if width >= 75:
        columns["threads"] = ("Thr:", "9876")
    targets = {key for key, *_ in app.mouse_map if key.startswith("sort:")}
    assert targets == {"sort:" + key for key in columns}
    for key, (label, value) in columns.items():
        assert header.index(label) == row.index(value)
        for col in range(header.index(label) + 1, header.index(label) + len(label) + 1):
            assert app._mouse_target(MouseEvent("click", col, 4)) == "sort:" + key
    for col, char in enumerate(header, 1):
        if char in " │":
            assert app._mouse_target(MouseEvent("click", col, 4)) is None


@pytest.mark.parametrize(
    "sort, reverse, label",
    [
        ("pid", False, "Pid↑"),
        ("arguments", True, "Command↓"),
        ("threads", False, "Thr↓"),
        ("memory", True, "↑Mem%"),
        ("cpu lazy", False, "↓Cpu%"),
        ("cpu direct", True, "↑Cpu%"),
    ],
)
def test_active_header_shows_actual_direction_and_maps_arrow(app, sort, reverse, label):
    app.proc_sort = sort
    app.proc_reversed = reverse
    app.cfg["proc_mem_bytes"] = False
    header = draw(app)[3]
    assert label in header
    assert header.count("↑") + header.count("↓") == 1
    arrow = next(i for i, char in enumerate(header, 1) if char in "↑↓")
    target = "cpu direct" if sort == "cpu lazy" else sort
    assert app._mouse_target(MouseEvent("click", arrow, 4)) == "sort:" + target


def test_tree_headers_preserve_alignment_without_offering_flat_sort(app):
    app.proc_tree = True
    header, row = draw(app)[3:5]
    assert header.index("Tree:") == row.index("worker")
    assert header.index("Thr:") == row.index("9876")
    assert header.index("Cpu%") == row.index("12.3")
    assert "↓" not in header and "↑" not in header
    assert not any(key.startswith("sort:") for key, *_ in app.mouse_map)


def test_detail_headers_leave_scrollbar_and_controls_free(app):
    app.detail = DetailView(1234, deque(), deque(), info=app.procs[0])
    app.procs *= 20
    rows = draw(app)
    header = rows[3 + DETAIL_ROWS]
    assert app._mouse_target(MouseEvent("click", header.index("Cpu%") + 1, 4 + DETAIL_ROWS)) == "sort:cpu direct"
    assert header.rstrip().endswith("↑│")
    assert app._mouse_target(MouseEvent("click", header.rindex("↑") + 1, 4 + DETAIL_ROWS)) is None
    assert app._mouse_target(MouseEvent("click", rows[2 + DETAIL_ROWS].index("filter") + 1, 3 + DETAIL_ROWS)) == "f"
