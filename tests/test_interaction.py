"""Dashboard interaction without waiting for a sampling tick."""

import pytest

from pybtop.app import App, CliOptions, Timings
from pybtop.cli import parse_args
from pybtop.collectors.processes import ProcessInfo
from pybtop.config import Config
from pybtop.defaults import DEFAULTS
from pybtop.keys import KeyDecoder, MouseEvent
from pybtop.ui.overlays import OPTIONS


@pytest.fixture
def app(monkeypatch):
    monkeypatch.setattr(App, "sample", lambda self: None)
    app = App(Config(DEFAULTS, {"shown_boxes": "proc", "proc_sorting": "pid"}), CliOptions(), "")
    app._all_procs = [
        ProcessInfo(1, 0, "init", "S", 1, 0, 0, 10, 100, mem_percent=2),
        ProcessInfo(2, 1, "worker", "S", 1, 0, 0, 20, 200, command="Run job", mem_percent=4),
    ]
    app._rebuild_process_list(app._all_procs)
    yield app
    app.gpu_reader.close()


def type_keys(app, data):
    for key in KeyDecoder().feed(data):
        app.handle_key(key)


def screen(app):
    return "\n".join("".join(c.char for c in row) for row in app._draw(80, 24).cells)


def test_filter_preview_edit_cancel_and_clear(app):
    type_keys(app, b"/run jb\x1b[Do")
    assert "Filter: run jo▏b" in screen(app)
    assert app.selected_pid == 2 and len(app.procs) == 1
    app.handle_key("enter")
    type_keys(app, b"f\x15zz")
    assert "No matches" in screen(app)
    app.handle_key("esc")
    assert app.filter_text == "run job" and app.selected_pid == 2
    app.handle_key("delete")
    assert len(app.procs) == 2 and app.selected_pid == 2
    type_keys(app, b"/init")
    assert app.selected_pid == 1
    app.handle_key("esc")
    assert app.selected_pid == 2


def test_long_filter_does_not_cover_sort_controls(app):
    app.shown.add("net")
    type_keys(app, b"/" + b"a" * 100 + b"z")
    assert "z▏" in screen(app)
    app.handle_key("enter")
    frame = screen(app)
    assert "… del" in frame and "No matches" in frame
    _, row, col, *_ = next(m for m in app.mouse_map if m[0] == "right")
    assert app._mouse_target(MouseEvent("click", col, row)) == "right"


def test_click_to_sort_reverse_and_restore_tree_children(app):
    screen(app)
    _, row, col, *_ = next(m for m in app.mouse_map if m[0] == "sort:memory")
    click = MouseEvent("click", col, row)
    app.handle_key(click)
    assert [p.pid for p in app.procs] == [2, 1]
    assert "↓MemB" in screen(app)
    app.handle_key(click)
    assert [p.pid for p in app.procs] == [1, 2]
    assert app.cfg["proc_reversed"] and app.selected_pid == 1
    type_keys(app, b"re-%")
    assert len(app.procs) == 1 and "6.0" in screen(app)
    app._change_option(next(i for i, opt in enumerate(OPTIONS) if opt[1] == "proc_tree"), 1)
    assert not app.proc_tree and len(app.procs) == 2
    assert app.procs[0].mem_percent == 4


def test_no_gpu_loads_nvml_only_when_enabled_and_is_not_saved(monkeypatch, tmp_path):
    loads = []

    def missing(name):
        loads.append(name)
        raise OSError(name)

    monkeypatch.setattr("pybtop.collectors.sensors.ctypes.CDLL", missing)
    path = tmp_path / "btop.conf"
    app = App(Config(DEFAULTS), parse_args(["--no-gpu"]), "")
    app.sample()
    assert loads == [] and app.cfg["show_gpu_info"] == "Off"
    app.save_config(str(path))
    assert not path.exists()

    app.handle_key("r")
    app.proc_reversed = app.cfg["proc_reversed"] = True
    app.save_config(str(path))
    assert 'show_gpu_info = "Auto"' in path.read_text()

    app.cfg["show_gpu_info"] = "Off"
    app.handle_key("5")
    app.sample()
    app.sample()
    assert loads == ["libnvidia-ml.so.1", "libnvidia-ml.so"]


def test_debug_timings_match_the_native_ports():
    times = Timings(start=1.0, sampled=1.02, first=1.05, frames=4, drawing=0.01)
    assert times.text() == "First frame 50.000ms, system 20.000ms, processes 20.000ms, 4 frames, mean draw 2.500ms"
