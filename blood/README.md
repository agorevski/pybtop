# pybtop-blood

A [Blood](https://github.com/anomalyco/blood) fork of the [Rust port](../rust/), with the same
panels, keys, mouse targets and options. Its colours follow btop 1.3.0 more
closely; see [Differences](#differences).
Linux x86-64 with glibc or macOS 15+ on Apple silicon, and a UTF-8 terminal of at least 80 columns by
24 rows.

## Build and run

Needs Blood v0.0.28 and Clang 16 or newer (on macOS, the Xcode Command Line Tools). The first build
fetches Blood's `terminal` package, pinned in `package.lock`.

```sh
cd blood
blood build -o pybtop-blood
./pybtop-blood
./pybtop-blood -u 500 -p 1 --no-gpu
./pybtop-blood --help
```

On x86-64 the default build needs an AVX2 CPU; use `BLOOD_CPU=generic blood build -o pybtop-blood` for others.

See the [Rust README](../rust/README.md#controls) for the controls. Settings are read from
`$XDG_CONFIG_HOME/pybtop/blood.conf`, or from `btop.conf` on first use, and changes are saved on
exit to `blood.conf` only.

## Test and measure

```sh
blood check && blood lint && blood test
python3 bench/compare.py --help
```

`bench/compare.py` runs the Rust and Blood release builds and the Python app side by side, each on its
own pseudo-terminal.

## Python, Rust and Blood compared

Measured on 31 December 2026: Xeon W-2295 (36 threads), Linux 6.8, about 620 processes, 4 GPUs,
Python 3.13.9, rustc 1.98.0, Blood 0.0.28, default release builds, all at `51dc4c0`. All three ran at
the same time on a lightly loaded machine (median load 2.5, including the benchmark). Medians of four
20-second runs; startup is the median of 30 launches.

| Scenario | Metric | Python | Rust | Blood | Python / Rust | Blood / Rust |
|---|---|---:|---:|---:|---:|---:|
| 2 s refresh, 120×40, no GPU | CPU, ms per second | 28.8 | 13.6 | 11.2 | 2.12 | 0.82 |
| | Mean draw, µs | 5,813 | 1,314 | 654 | 4.48 | 0.50 |
| | PSS, MiB | 15.46 | 2.54 | 2.84 | 6.07 | 1.12 |
| | RSS, MiB | 18.77 | 5.14 | 5.40 | 3.66 | 1.05 |
| | Terminal output, bytes/s | 8,773 | 3,483 | 2,404 | 2.44 | 0.68 |
| 2 s refresh, 120×40, 4 GPUs | CPU, ms per second | 35.7 | 17.7 | 15.2 | 1.98 | 0.83 |
| | PSS, MiB | 31.05 | 18.17 | 18.44 | 1.71 | 1.02 |
| 2 s refresh, 200×60, no GPU | CPU, ms per second | 32.9 | 16.1 | 12.3 | 1.99 | 0.78 |
| | Mean draw, µs | 11,029 | 2,340 | 965 | 4.79 | 0.41 |
| | PSS, MiB | 16.22 | 3.10 | 3.07 | 5.24 | 1.00 |
| 2 s refresh, 200×60, 4 GPUs | CPU, ms per second | 37.1 | 20.1 | 15.1 | 1.87 | 0.76 |
| | PSS, MiB | 31.95 | 18.74 | 18.68 | 1.70 | 1.00 |
| 100 ms refresh, 120×40, no GPU | CPU, ms per second | 338 | 247 | 193 | 1.37 | 0.78 |
| | Refreshes per second | 6.0 | 10 | 10 | | |
| | PSS, MiB | 16.17 | 2.72 | 3.16 | 5.93 | 1.16 |
| 100 ms refresh, 120×40, 4 GPUs | CPU, ms per second | 322 | 324 | 267 | 1.00 | 0.83 |
| | Refreshes per second | 4.5 | 10 | 10 | | |
| 20 keys/s, 120×40, no GPU | CPU, ms per second | 265 | 38.5 | 24.5 | 6.87 | 0.63 |
| Startup, 120×40, no GPU | First output byte, ms | 161 | 2.53 | 3.65 | 65 | 1.46 |
| | Complete first frame, ms | 165 | 5.11 | 4.42 | 33 | 0.87 |
| Size on disk | KiB | 196, plus Python | 1,188 | 1,341 | | 1.13 |

Ratios are medians of paired runs. In an earlier check, Rust against itself varied by about ±2% in
the median and ±10% in single runs. The Blood / Rust first-frame ratios of single launches ranged from
0.43 to 1.94, so treat that startup difference as slight. Compare the ratios, not the raw CPU times,
between runs: the processor's clock speed changes with load.

The Python app differs in ways that affect its numbers:

- **It waits a full interval after each refresh finishes.** At 100 ms it falls behind, so its CPU figures
  there cover less work. Per refresh it used about 2.3 times as much CPU as Rust without GPUs.
- **It redraws once per refresh.** Rust and Blood also redraw every second for the clock.
- **It takes a full sample before its first frame.** Rust and Blood draw first and fill in the readings.
- **Its screens are similar, not identical.**

Its memory figure includes the Python interpreter, measured with a private copy so that other Python
programs don't lower it.

### Why Rust and Blood differ

These runs predate the switch to btop's colours. In a short check afterwards, CPU use, drawing time and
memory relative to Rust were about the same. Moving the selection now recolours every process row, so at
20 keys/s Blood writes about six times as many bytes as Rust, where it used to write fewer.

**This compares two programs, not two languages.** Known causes of the gap:

- **Fewer system calls.** Blood's process sampler opens paths relative to `/proc` and reads each file
  once. Rust's `read_to_end` also asks for the size and position and reads again to find the end. Over
  10 seconds at a 500 ms refresh that was 110,000 calls for Rust and 69,000 for Blood. The same
  change would work in Rust.
- **Different terminal libraries.** Rust uses ratatui and crossterm; Blood uses its own `terminal`
  package, which writes about 30% fewer bytes for the same frames.
- **Not the CPU target.** In an earlier run, building Rust for AVX2, or Blood without it, changed little.

With GPU monitoring on, NVIDIA's library accounts for most of the memory in both.

## Differences

From the Rust port:

- Colours follow btop 1.3.0's Default theme and source: tall graphs are coloured by height, idle graphs
  stay grey, process rows are tinted by use and fade with distance from the selection, and the background
  is true black instead of the terminal's own black.
- No process is selected until you navigate or click the list, as in btop. `t`, `k`, `s` and Enter do
  nothing until then, and Up from the first row clears the selection.
- `-lc`, `-t` and `+t` last for one run. Press `L` to change the saved colour mode.
- A resized or overdrawn double-width character is blanked, where Rust can leave half of it behind.
- Lowercasing for sorting and filtering maps one character to one, so `İ` and a final `Σ` differ.
- An error reading or writing the terminal is reported in Blood's own words.
- On macOS, as in the Rust port, disk activity, temperatures, battery and GPU readings are not
  collected, and other users' processes show no CPU, memory or thread figures unless run as root.
- Blood is pre-alpha software; expect to change this code when upgrading the compiler.
