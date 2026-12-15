# pybtop-rs

A native Linux and macOS port of pybtop. No Python interpreter, external monitoring commands, or
NVIDIA development headers are required. Use a UTF-8 terminal at least 80 columns by 24 rows.

## Build once, run directly

From this directory with a recent stable Rust toolchain:

```sh
cargo build --release --locked
./target/release/pybtop-rs
./target/release/pybtop-rs -u 500 -p 1
./target/release/pybtop-rs --no-gpu
./target/release/pybtop-rs --help
```

Cargo uses four build jobs by default in this repository to reduce peak compiler memory.
For smaller machines use `cargo build --release --locked -j 2` or `-j 1`.

On NVIDIA machines, `--no-gpu` skips loading the driver libraries at startup without changing
your saved preference. Press `5` to turn GPU monitoring on or off. Hiding the GPU readings
or CPU panel releases the NVML collector; some driver memory may remain mapped until exit.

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

The numbered panel titles and border controls are clickable. The CPU border holds the menu,
preset, clock and refresh interval. GPU readings share the CPU panel. Click process headings
to sort, or click a selected row to inspect it. Use the mouse wheel to navigate.
On Linux, signal delivery requires `pidfd` support; the process start time is checked after
pinning the process, so a reused PID is never targeted. macOS has no pidfd: the start time is
checked immediately before `kill()`, which leaves a very small reuse window.

## macOS

The same binary builds natively on macOS (Intel and Apple silicon) from the same commands. Data
comes from public system interfaces (Mach host statistics, sysctl, libproc, `getfsstat` and the
routing table) rather than `/proc`. Memory "used" follows Activity Monitor (app + wired +
compressed). Some readings are not available yet because they need IOKit:

- disk read/write rates and activity, CPU temperature and battery state are not shown;
- CPU frequency is shown on Intel Macs only;
- processes owned by other users are listed, but their CPU, memory, thread counts and
  arguments are only readable when running as root;
- NVIDIA GPU monitoring is Linux-only.

## Settings and differences

On first use, supported settings are read from `$XDG_CONFIG_HOME/pybtop/btop.conf`
(normally `~/.config/pybtop/btop.conf`). Changed preferences are saved on exit to **`rust.conf`**
in the same directory, never to the Python file. The Rust port follows pybtop's Default colors,
braille graphs and panel layout. `cpu_bottom`, `proc_left` and `mem_below_net` control panel
positions. Preset 1 puts processes above CPU. Custom theme files and preset definitions
aren't loaded. `-lc` and `-t` select basic colors.
Process commands are read up to 64 KiB. GPU readings are optional and depend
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
