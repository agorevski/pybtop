# pybtop-rs

A native Linux port of pybtop. No Python interpreter, external monitoring commands, or NVIDIA
development headers are required. Use a UTF-8 terminal at least 80 columns by 24 rows.

## Build once, run directly

From this directory with a recent stable Rust toolchain:

```sh
cargo build --release --locked
./target/release/pybtop-rs
./target/release/pybtop-rs -u 500 -p 1
./target/release/pybtop-rs --help
```

For a command on your PATH, use `cargo install --locked --path .` with Cargo's bin directory
on your PATH. Run the executable rather than `cargo run` to skip Cargo's startup checks.

The terminal opens without waiting for a full scan. System metrics, process data, and optional
NVIDIA NVML readings arrive independently. Input wakes the display immediately, independent
of the sampling interval. Ratatui writes changed cells rather than repainting the screen.
Rate counters need two samples. If a collector falls behind, only one more refresh is queued.

## Controls

| Key | Action |
|---|---|
| `?` / `o` / `m` | Help, options, menu |
| `q` / Ctrl+C | Quit (in a dialog, `q` closes it) |
| `1`–`5` | Toggle CPU, memory, network, processes, GPUs |
| `p` / `P` | Cycle the four built-in layouts |
| `w` / Space | Pause or resume sampling; Space folds branches in the tree |
| `+` / `-` | Change refresh interval by 100 ms, or expand/collapse in the tree |
| `d` / `i` | Show disks / switch disk capacity to I/O rates |
| `b` / `n` | Previous / next network interface |
| `a` / `y` / `z` | Auto scale, synchronize chart ranges, reset displayed totals |
| Up / Down, PgUp / PgDn, Home / End | Navigate processes |
| Enter | Show or hide process details |
| Left / Right, `r` | Cycle sort columns, reverse order |
| `e` / `c` / `%` | Tree view, per-core CPU, memory units |
| `/` or `f` | Filter by name, command, user or PID as you type |
| Enter / Esc / Ctrl+U | Apply, cancel, or clear filter input; Delete clears an applied filter |
| `t` / `k` / `s` | Request termination, kill, or a custom signal; only `y` confirms |

Click panel labels and footer shortcuts, click headings to sort, or click a selected row to
inspect it. Use the mouse wheel to navigate. Signal delivery requires Linux `pidfd` support;
the process start time is checked before delivery to avoid targeting a reused PID.

## Settings and differences

On first use, supported settings are read from `$XDG_CONFIG_HOME/pybtop/btop.conf`
(normally `~/.config/pybtop/btop.conf`). Changed preferences are saved on exit to **`rust.conf`**
in the same directory, never to the Python file. The Rust port uses a compact native layout,
its own palette and built-in presets rather than loading Python's themes and custom preset
definitions. `-lc` and `-t` select basic colors. The detail view is a summary, not the Python
history graphs. Process commands are read up to 64 KiB. GPU readings are optional and depend
on the installed driver and device.

## Validate and measure

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --check
./target/release/pybtop-rs --debug
```

`--debug` reports time from entry into the program to its first frame, first system and
process samples, and mean drawing time on exit. These are local measurements, not guarantees:
terminal size, workload, process count, driver initialization, and remote terminal latency vary.
