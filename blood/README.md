# pybtop-blood

A [Blood](https://github.com/anomalyco/blood) fork of the [Rust port](../rust/), with the same
panels, keys, mouse targets and options. It draws the same frames; see [Differences](#differences).
Linux x86-64 with glibc, and a UTF-8 terminal of at least 80 columns by 24 rows.

## Build and run

Needs Blood v0.0.28 and Clang 16 or newer. The first build fetches Blood's `terminal` package,
pinned in `package.lock`.

```sh
cd blood
blood build -o pybtop-blood
./pybtop-blood
./pybtop-blood -u 500 -p 1 --no-gpu
./pybtop-blood --help
```

The default build needs an AVX2 CPU; use `BLOOD_CPU=generic blood build -o pybtop-blood` for others.

See the [Rust README](../rust/README.md#controls) for the controls. Settings are read from
`$XDG_CONFIG_HOME/pybtop/blood.conf`, or from `btop.conf` on first use, and changes are saved on
exit to `blood.conf` only.

## Test and measure

```sh
blood check && blood lint && blood test
python3 bench/compare.py --help
```

`bench/compare.py` runs the Rust and Blood release builds side by side, each on its own pseudo-terminal.

## Rust and Blood compared

Measured on 31 December 2026: Xeon W-2295 (36 threads), Linux 6.8, about 620 processes, 4 GPUs,
rustc 1.98.0, Blood 0.0.28, default release builds, both ports at `d4d6091`. Both ran at the same
time on an otherwise quiet machine (median load 0.6). Medians of four 20-second runs; startup is the
median of 30 launches.

| Scenario | Metric | Rust | Blood | Blood / Rust |
|---|---|---:|---:|---:|
| 2 s refresh, 120×40, no GPU | CPU, ms per second | 14.2 | 11.7 | 0.81 |
| | Mean draw, µs | 1,298 | 661 | 0.51 |
| | PSS, MiB | 2.49 | 2.84 | 1.13 |
| | RSS, MiB | 5.07 | 5.40 | 1.07 |
| | Terminal output, bytes/s | 2,818 | 1,926 | 0.68 |
| 2 s refresh, 120×40, 4 GPUs | CPU, ms per second | 18.6 | 15.5 | 0.83 |
| | PSS, MiB | 18.43 | 18.77 | 1.02 |
| 2 s refresh, 200×60, no GPU | CPU, ms per second | 16.5 | 12.8 | 0.77 |
| | Mean draw, µs | 2,292 | 973 | 0.43 |
| | PSS, MiB | 3.07 | 3.07 | 1.00 |
| 2 s refresh, 200×60, 4 GPUs | CPU, ms per second | 21.6 | 16.6 | 0.78 |
| | PSS, MiB | 19.03 | 19.05 | 1.00 |
| 100 ms refresh, 120×40, no GPU | CPU, ms per second | 249 | 201 | 0.81 |
| | PSS, MiB | 2.71 | 3.10 | 1.15 |
| 100 ms refresh, 120×40, 4 GPUs | CPU, ms per second | 326 | 275 | 0.84 |
| 20 keys/s, 120×40, no GPU | CPU, ms per second | 39.6 | 25.3 | 0.64 |
| Startup, 120×40, no GPU | First output byte, ms | 2.72 | 3.97 | 1.45 |
| | Complete first frame, ms | 5.27 | 4.72 | 0.90 |
| Binary | Size, KiB | 1,188 | 1,341 | 1.13 |

Ratios are medians of paired runs. In an earlier check, Rust against itself varied by about ±2% in
the median and ±10% in single runs. The first-frame ratios of single launches ranged from 0.72 to
1.79, so treat the startup difference as slight. Compare the ratios, not the raw CPU times, between
runs: the processor's clock speed changes with load.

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

- A resized or overdrawn double-width character is blanked, where Rust can leave half of it behind.
- Lowercasing for sorting and filtering maps one character to one, so `İ` and a final `Σ` differ.
- An error reading or writing the terminal is reported in Blood's own words.
- Blood is pre-alpha software; expect to change this code when upgrading the compiler.
