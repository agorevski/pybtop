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

Measured on 31 December 2026: Xeon W-2295 (36 threads), Linux 6.8, about 640 processes, 4 GPUs,
rustc 1.98.0, Blood 0.0.28, default release builds, with the Rust port at `c78ddbe`. Both ran at the same time. Medians of four
20-second runs; startup is the median of 30 launches.

| Scenario | Metric | Rust | Blood | Blood / Rust |
|---|---|---:|---:|---:|
| 2 s refresh, 120×40, no GPU | CPU, ms per second | 14.5 | 11.8 | 0.82 |
| | Mean draw, µs | 1,284 | 664 | 0.52 |
| | PSS, MiB | 2.45 | 2.79 | 1.14 |
| | RSS, MiB | 5.06 | 5.36 | 1.06 |
| | Terminal output, bytes/s | 2,326 | 1,612 | 0.70 |
| 2 s refresh, 120×40, 4 GPUs | CPU, ms per second | 18.7 | 15.8 | 0.84 |
| | PSS, MiB | 18.02 | 18.41 | 1.02 |
| 2 s refresh, 200×60, no GPU | CPU, ms per second | 15.6 | 11.8 | 0.75 |
| | Mean draw, µs | 2,205 | 964 | 0.43 |
| | PSS, MiB | 3.07 | 3.01 | 0.99 |
| 100 ms refresh, 120×40, no GPU | CPU, ms per second | 248 | 199 | 0.80 |
| | PSS, MiB | 2.76 | 3.09 | 1.12 |
| 20 keys/s, 120×40, no GPU | CPU, ms per second | 26.1 | 17.6 | 0.68 |
| Startup, 120×40, no GPU | Complete first frame, ms | 5.55 | 4.97 | 0.89 |
| Binary | Size, KiB | 1,180 | 1,341 | 1.14 |

Ratios are medians of paired runs. Rust against itself varied by about ±2% in the median and
±10% in single runs. The first-frame ratios of single launches ranged from 0.47 to 2.12, so treat
the startup difference as slight. Another program was using much of the CPU during the 20 keys/s runs.

**This compares two programs, not two languages.** Known causes of the gap:

- **Fewer system calls.** Blood's process sampler opens paths relative to `/proc` and reads each file
  once. Rust's `read_to_end` also asks for the size and position and reads again to find the end. Over
  10 seconds at a 500 ms refresh that was 119,000 calls for Rust and 75,000 for Blood. The same
  change would work in Rust.
- **Different terminal libraries.** Rust uses ratatui and crossterm; Blood uses its own `terminal`
  package, which writes about 30% fewer bytes for the same frames.
- **Not the CPU target.** Building Rust for AVX2, or Blood without it, changed little.

With GPU monitoring on, NVIDIA's library accounts for most of the memory in both.

## Differences

- A resized or overdrawn double-width character is blanked, where Rust can leave half of it behind.
- Lowercasing for sorting and filtering maps one character to one, so `İ` and a final `Σ` differ.
- An error reading or writing the terminal is reported in Blood's own words.
- Blood is pre-alpha software; expect to change this code when upgrading the compiler.
