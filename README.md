# pybtop

> **Your whole machine, at a glance, in pure Python.** CPU, memory, disks, network, processes and NVIDIA GPUs in one btop-style terminal dashboard, with zero third-party dependencies.

![pybtop showing CPU, GPU, memory, disk, network and process panels under load](docs/pybtop.png)

A clean-room Python re-implementation of the [btop++](https://github.com/aristocratos/btop) 1.3.0
terminal resource monitor, reverse engineered from the installed binary and its observable behaviour.
It uses only the Python standard library (plus `ctypes` for NVIDIA NVML).

Prefer a native executable? The [Rust port](rust/) runs independently of Python on Linux and macOS. Build once with
`cargo build --release --locked --manifest-path rust/Cargo.toml`, then run `./rust/target/release/pybtop-rs`.
The [Blood fork](blood/) has the same panels, with btop's own colours, on x86-64 Linux and Apple silicon Macs; build it with
`cd blood && blood build -o pybtop-blood`.

See [docs/REVERSE_ENGINEERING.md](docs/REVERSE_ENGINEERING.md) for how the behaviour was derived,
what was verified, and what is not reproduced.

## Requirements

- Linux (reads `/proc` and `/sys`)
- Python 3.10+
- A UTF-8 locale and an interactive terminal of at least 80x24
- Optional: NVIDIA driver (`libnvidia-ml.so`) for GPU boxes; `/usr/share/btop/themes` for the shipped themes

## Run

```sh
python3 -m pybtop                 # from this directory
python3 -m pybtop -p 1 -u 1000    # start with preset 1 and a 1 s update interval
python3 -m pybtop -lc             # low-colour (256-colour) output
python3 -m pybtop --no-gpu        # skip loading NVIDIA libraries; press 5 to turn GPUs on
```

Command-line flags, error messages and exit codes follow btop 1.3.0 (`-h`, `-v`, `-lc`, `-t`, `+t`,
`-p`, `-u`, `--utf-force`, `--debug`). `--no-gpu` is an addition and lasts for one run.

## Keys

| Key | Action |
|---|---|
| `q`, `Ctrl+C` | Quit |
| `h`, `?`, `F1` | Help (arrows, PgUp/PgDn or wheel to page) |
| `o`, `F2` | Options (`↑ ↓` select, `←` `→` / Enter change, `Esc` close) |
| `Esc`, `m` | Menu (Options / Help / Quit) |
| `1`–`4` | Toggle CPU / MEM / NET / PROC boxes |
| `5` | Toggle GPU boxes |
| `d` | Toggle disks sub-box in MEM |
| `p` / `P` | Cycle presets forwards / backwards |
| `+` / `-` | Update interval ±100 ms |
| `↑ ↓ PgUp PgDn Home End` | Move in the process list |
| `←` `→` | Previous / next sort column in list view, or click a column heading; click again to reverse |
| `r` | Reverse sort |
| `e` | Tree view (`Space` or `+` / `-` expand and collapse the selected node) |
| `c` | Per-core process CPU% |
| `%` | Switch process memory between bytes and percentage |
| `f` or `/` | Live filter by name, command, PID or user. Enter applies, Esc restores the previous filter and selection, Delete clears an applied filter. |
| While filtering | `←` `→` Home End move the cursor, Backspace/Delete edit, Ctrl+U clears the input |
| `b` / `n` | Previous / next network interface |
| `a`, `y`, `z` | Net auto-scale, synced scale, reset totals |
| Enter | Toggle the process detail panel for the selected process |
| `t`, `k`, `s` | SIGTERM / SIGKILL / enter a signal number, each behind a `y` confirmation |

Mouse input works as in btop: click buttons, menus, process rows, per-core and disk/net controls,
and scroll the process list with the wheel.

## Configuration

Settings live in `$XDG_CONFIG_HOME/pybtop/btop.conf` (default `~/.config/pybtop/btop.conf`), in the
same `key = value` format and with the same key names as btop. pybtop writes this file only when
settings change, and never touches `~/.config/btop/`. User themes go in `~/.config/pybtop/themes/`;
the system themes in `/usr/share/btop/themes` are read as well. Saving keeps the existing file's
comments and unknown keys and rewrites only the values that changed.

`--debug` writes a btop-style log to `$XDG_CONFIG_HOME/pybtop/btop.log` (default
`~/.config/pybtop/btop.log`); log lines never go to the terminal. On exit it also prints
startup and drawing times.

## Layout of the code

```
pybtop/
  cli.py              argument parsing, locale/tty checks, exit codes
  app.py              state, sampling loop, key handling, terminal loop, config saving
  config.py           btop.conf parsing and writing
  defaults.py         default value for every config key
  presets.py          preset string parsing and selection
  theme.py            theme files and the built-in Default palette
  keys.py             escape-sequence decoding
  fmt.py              floating_humanizer (btop's size/rate formatting), percentages, temperatures
  collectors/         /proc and /sys readers (cpu, memory/disks, network, processes, sensors/GPU)
  render/ansi.py      ANSI output, colour handling, gradients, cell canvas
  ui/pen.py           btop drawing core: 1-based cursor pen, createBox, Meter, braille Graph
  ui/layout.py        box rectangles from btop's calcSizes (GPU build)
  ui/btop_cpu.py      CPU box (graphs, per-GPU columns, meter sub-box, per-core rows, GPU rows)
  ui/btop_boxes.py    MEM, NET and PROC boxes
  ui/palette.py       resolved theme colours for drawing
  ui/overlays.py      help, options, menu and prompt overlays
tests/                pytest unit tests (parsers, arithmetic, layout, graph/humanizer, key decoding)
```

## Tests

```sh
python3 -m pytest -q tests
```

## Python, Rust and Blood performance

<!-- metrics:start -->
| | Python | Rust | Blood | Python / Rust | Blood / Rust |
|---|---:|---:|---:|---:|---:|
| CPU, 2 s refresh | 28.8 ms/s | 13.6 ms/s | 11.2 ms/s | 2.12 | 0.82 |
| CPU, 2 s refresh, 4 GPUs | 35.7 ms/s | 17.7 ms/s | 15.2 ms/s | 1.98 | 0.83 |
| CPU, 100 ms refresh | 338 ms/s\* | 247 ms/s | 193 ms/s | 1.37\* | 0.78 |
| CPU, 20 keys/s | 265 ms/s | 38.5 ms/s | 24.5 ms/s | 6.87 | 0.63 |
| Mean time to draw a frame | 5,813 µs | 1,314 µs | 654 µs | 4.48 | 0.50 |
| Memory (PSS), 120×40 terminal | 15.46 MiB | 2.54 MiB | 2.84 MiB | 6.07 | 1.12 |
| Memory (PSS), 200×60 terminal | 16.22 MiB | 3.10 MiB | 3.07 MiB | 5.24 | 1.00 |
| Memory (PSS), 4 GPUs | 31.05 MiB | 18.17 MiB | 18.44 MiB | 1.71 | 1.02 |
| Startup to complete first frame | 165 ms | 5.11 ms | 4.42 ms | 33 | 0.87 |
| Size on disk | 196 KiB, plus Python | 1,188 KiB | 1,341 KiB | | 1.13 |
<!-- metrics:end -->

\* Python can't keep up with a 100 ms refresh. It managed about 6 refreshes a second against 10 for the
others, so each refresh cost it about 2.3 times as much CPU as Rust.

Lower is better. Measured on 31 December 2026 with Python 3.13: medians from all three running at the
same time on a lightly loaded 36-thread Xeon W-2295 with about 620 processes, in a 120×40 terminal at
a 2 s refresh without GPUs unless noted. The Python app redraws once per refresh, while the other two
also redraw every second for the clock. The programs also differ in design, so this doesn't compare
the languages themselves. See [the method, causes and noise](blood/README.md#python-rust-and-blood-compared),
or rerun it with `python3 blood/bench/compare.py`.

## Known differences from btop

- At the default configuration the full-screen frame is a port of btop 1.3.0's layout and drawing rules. Against btop captures at 80x24, 120x40 and 160x50, box-drawing glyphs match 99–100%. The remaining differences are live values (percentages, process rows, disk I/O and the selection counter).
- Battery and ZFS support were checked only against fake sysfs and fixture text: the reference machine has no battery or ZFS. ZFS pool I/O counters (`objset` kstats) are not read, so ZFS disks show no I/O graph.
- The disk I/O badge on the MEM top border is not drawn at 160x50, and with `proc_left` one disk label cell in MEM can be off.
- The process detail panel's memory value is RSS from `stat`; btop reads smaps. Tree corner glyphs are not reproduced.
- Clickable column headings, live search and compact help extend the btop 1.3.0 interface. Clicking CPU selects current CPU usage (`cpu direct`); the default `cpu lazy` sort is available via the sort arrows.
- `log_level` is not implemented; a SIGTERM or SIGKILL exit skips the final log line and config save.
- `cpu lazy` sorting follows btop's source: processes are ordered by lifetime CPU and re-sorted every refresh, not only on the top process's cycle.
- The menu labels and the confirmation dialogs for `t`/`k`/`s` are this project's own design: btop's menu labels and dialogs were not observable.
- The TTY theme uses btop 1.3.0's built-in 16-colour table (from upstream `src/btop_theme.cpp`), not a rendered `btop --tty` capture comparison.
- Attribution: the geometry and drawing rules in `pybtop/ui/` follow btop's Apache-2.0 source (v1.3.0), cross-checked against the installed binary's screens. See docs/REVERSE_ENGINEERING.md.
