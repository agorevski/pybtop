#!/usr/bin/env python3
"""Benchmark interactive terminal monitors side by side on Linux.

A program is an executable, or a directory with a `__main__.py`, which runs under the Python running
this script. Each gets its own pty and an empty XDG_CONFIG_HOME. In the steady-state scenarios all of
them run at the same time, so host load hits every one alike; startup is timed one launch at a
time. Launch order rotates between repeats. Ratios are paired: each repeat is compared with the
first binary in that same repeat, and the median ratio is shown with its range.

    python3 blood/bench/compare.py
    python3 blood/bench/compare.py --scenario idle --duration 60 --repeat 5 --json out.json
    python3 blood/bench/compare.py rust=rust/target/release/pybtop-rs python=pybtop
"""

import argparse
import contextlib
import fcntl
import json
import os
import platform
import re
import select
import shutil
import signal
import statistics
import struct
import sys
import tempfile
import termios
import time
import unicodedata
from dataclasses import dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
DEFAULTS = {
    "rust": REPO / "rust/target/release/pybtop-rs",
    "blood": REPO / "blood/pybtop-blood",
    "python": REPO / "pybtop",
}
TICK = os.sysconf("SC_CLK_TCK")
ANSI = re.compile(
    rb"\x1b\[[0-?]*[ -/]*[@-~]|\x1b[\]P_^X].*?(?:\x07|\x1b\\)|\x1b[ -/]*[0-~]", re.S
)
QUERY = re.compile(rb"\x1b\[(?:0?c|[56]n|\?(\d+)\$p)")


@dataclass(frozen=True)
class Scenario:
    about: str
    interval: int = 2000
    size: tuple = (120, 40)
    gpu: bool = False
    keys: float = 0.0

    def args(self):
        return ["-u", str(self.interval), "--debug"] + ([] if self.gpu else ["--no-gpu"])


SCENARIOS = {
    "idle": Scenario("2000 ms, 120x40, no GPU"),
    "gpu": Scenario("2000 ms, 120x40, GPU", gpu=True),
    "large": Scenario("2000 ms, 200x60, no GPU", size=(200, 60)),
    "large-gpu": Scenario("2000 ms, 200x60, GPU", size=(200, 60), gpu=True),
    "stress": Scenario("100 ms, 120x40, no GPU", interval=100),
    "stress-gpu": Scenario("100 ms, 120x40, GPU", interval=100, gpu=True),
    "input": Scenario("2000 ms, 120x40, no GPU, Down/Up keys", keys=20.0),
}

# Key, label, decimals.
STEADY = [
    ("cpu_ms_s", "CPU, ms per s", 3),
    ("user_ms_s", "- user (10 ms ticks)", 2),
    ("sys_ms_s", "- system (10 ms ticks)", 2),
    ("rss_mib", "RSS, MiB", 2),
    ("pss_mib", "PSS, MiB", 2),
    ("dirty_mib", "Private dirty, MiB", 2),
    ("anon_mib", "Anonymous, MiB", 2),
    ("peak_mib", "Peak RSS, MiB", 2),
    ("threads", "Threads", 0),
    ("vol_s", "Voluntary switches/s", 1),
    ("invol_s", "Involuntary switches/s", 2),
    ("faults_s", "Minor faults/s", 1),
    ("bytes_s", "Output, bytes/s", 0),
    ("frames", "Frames, whole run", 0),
    ("mean_draw_us", "Mean draw, us", 1),
]
STARTUP = [
    ("first_byte_ms", "exec to first output byte, ms", 2),
    ("first_frame_ms", "exec to complete first frame, ms", 2),
    ("app_first_ms", "app: first frame, ms", 2),
    ("app_system_ms", "app: system sample shown, ms", 2),
    ("app_processes_ms", "app: process sample shown, ms", 2),
    ("cpu_ms", "CPU for the whole short run, ms", 2),
]


class BenchError(Exception):
    pass


@dataclass(frozen=True)
class Program:
    source: Path
    argv: tuple
    env: dict
    bytes: int


def millis(text):
    """`1.23ms`, `Some(450.1µs)` or `None`, in milliseconds."""
    m = re.search(r"([\d.]+)\s*(ns|us|µs|μs|ms|s)\b", text)
    if not m:
        return None
    scale = {"ns": 1e-6, "ms": 1.0, "s": 1e3}.get(m[2], 1e-3)
    return float(m[1]) * scale


def debug_line(output):
    text = ANSI.sub(b"", output).decode("utf-8", "replace")
    found = re.findall(
        r"First frame (.+?), system (.+?), processes (.+?), (\d+) frames, mean draw (\S+)", text
    )
    if not found:
        return {}
    first, system, processes, frames, draw = found[-1]
    draw = millis(draw)
    return {
        "app_first_ms": millis(first),
        "app_system_ms": millis(system),
        "app_processes_ms": millis(processes),
        "frames": int(frames),
        "mean_draw_us": None if draw is None else draw * 1e3,
    }


def first_frame_offset(data, width, height):
    """Offset just past the glyph that closes the bottom-right corner, or None.

    Follows the cursor through the escape codes a diffing renderer uses. Every layout ends in a
    box corner there, and it is the last cell of a frame drawn row by row.
    """
    row = col = 1
    at = 0
    last = " "
    while at < len(data):
        byte = data[at]
        if byte == 0x1B:
            m = ANSI.match(data, at)
            if not m:
                at += 1
                continue
            seq = m[0]
            at = m.end()
            if seq[:2] != b"\x1b[":
                continue
            final = chr(seq[-1])
            nums = [int(n) if n.isdigit() else 0 for n in seq[2:-1].split(b";")]
            n = max(nums[0], 1)
            if final in "Hf":
                row, col = n, max(nums[1], 1) if len(nums) > 1 else 1
            elif final == "G":
                col = n
            elif final == "d":
                row = n
            elif final == "A":
                row -= n
            elif final == "B":
                row += n
            elif final == "C":
                col += n
            elif final == "D":
                col = max(col - n, 1)
            elif final == "E":
                row, col = row + n, 1
            elif final == "b" and seq[2:3] != b"?":
                col += n
                if last == "╯" and row == height and col > width:
                    return at
            continue
        if byte < 0x20 or byte == 0x7F:
            if byte == 0x0D:
                col = 1
            elif byte == 0x0A:
                row = min(row + 1, height)
            elif byte == 0x08:
                col = max(col - 1, 1)
            at += 1
            continue
        size = 1 if byte < 0x80 else 2 if byte < 0xE0 else 3 if byte < 0xF0 else 4
        last = data[at : at + size].decode("utf-8", "replace")
        at += size
        if col > width:
            row, col = row + 1, 1
        if last == "╯" and row == height and col == width:
            return at
        if not unicodedata.combining(last[0]):
            col += 2 if unicodedata.east_asian_width(last[0]) in "WF" else 1
    return None


@dataclass
class Child:
    name: str
    pid: int
    fd: int
    started: int
    size: tuple
    count: int = 0
    first_byte: int = 0
    chunks: list = field(default_factory=list)
    keep: bool = True
    tail: bytes = b""
    recent: bytes = b""
    open: bool = True
    status: int = None
    cpu_s: float = 0.0

    def read(self):
        """Takes what the pty has now; answers simple terminal queries like a plain xterm."""
        try:
            data = os.read(self.fd, 65536)
        except BlockingIOError:
            return
        except OSError:
            data = b""
        now = time.monotonic_ns()
        if not data:
            self.open = False
            return
        self.first_byte = self.first_byte or now
        self.count += len(data)
        if self.keep:
            self.chunks.append((now, data))
        self.recent = (self.recent + data)[-4096:]
        seen = self.tail + data
        for m in QUERY.finditer(seen):
            if m.end() <= len(self.tail):
                continue
            if m[1]:
                self.write(b"\x1b[?%s;0$y" % m[1])
            elif m[0].endswith(b"c"):
                self.write(b"\x1b[?62;22c")
            else:
                self.write(b"\x1b[0n" if m[0].endswith(b"5n") else b"\x1b[1;1R")
        self.tail = seen[-24:]

    def write(self, data):
        with contextlib.suppress(OSError):
            os.write(self.fd, data)

    def output(self):
        return b"".join(data for _, data in self.chunks)

    def reap(self, block=False):
        if self.status is None:
            pid, status, usage = os.wait4(self.pid, 0 if block else os.WNOHANG)
            if pid:
                self.status = status
                self.cpu_s = usage.ru_utime + usage.ru_stime
        return self.status is not None


class Runner:
    """Owns every child, so that leaving the `with` block always ends them all."""

    def __init__(self, work):
        self.work = work
        self.children = []
        self.serial = 0

    def __enter__(self):
        return self

    def __exit__(self, *_):
        for c in self.children:
            if not c.reap():
                with contextlib.suppress(ProcessLookupError):
                    os.killpg(c.pid, signal.SIGKILL)
                c.reap(block=True)
            with contextlib.suppress(OSError):
                os.close(c.fd)
        self.children.clear()

    def launch(self, name, program, args, size):
        self.serial += 1
        config = self.work / f"config-{self.serial}"
        config.mkdir()
        # A short fixed environment: NO_COLOR, TERM_PROGRAM or LINES could change what is drawn.
        env = {k: os.environ[k] for k in ("PATH", "HOME", "USER", "LD_LIBRARY_PATH", "TZ") if k in os.environ}
        env.update(
            XDG_CONFIG_HOME=str(config), TERM="xterm-256color", COLORTERM="truecolor", LANG="C.UTF-8"
        )
        env.update(program.env)
        argv = [*program.argv, *args]
        window = struct.pack("HHHH", size[1], size[0], 0, 0)
        ready, stamp = os.pipe()
        pid, fd = os.forkpty()
        if pid == 0:
            try:
                fcntl.ioctl(0, termios.TIOCSWINSZ, window)
                for sig in (signal.SIGINT, signal.SIGTERM, signal.SIGHUP, signal.SIGPIPE):
                    signal.signal(sig, signal.SIG_DFL)
                os.write(stamp, struct.pack("q", time.monotonic_ns()))
                os.execve(argv[0], argv, env)
            finally:
                os._exit(127)
        os.close(stamp)
        # Another child holding this master would keep the pty open after we close it.
        os.set_inheritable(fd, False)
        os.set_blocking(fd, False)
        child = Child(name, pid, fd, 0, size)
        self.children.append(child)
        started = os.read(ready, 8)
        os.close(ready)
        if len(started) != 8:
            raise BenchError(f"{name}: could not start {program.source}")
        child.started = struct.unpack("q", started)[0]
        return child

    def pump(self, until, stop=None):
        """Drains every pty until the monotonic time `until` (ns), or until `stop()`."""
        poller = select.poll()
        live = {c.fd: c for c in self.children if c.open}
        for fd in live:
            poller.register(fd, select.POLLIN)
        while not (stop and stop()):
            left = until - time.monotonic_ns()
            if left <= 0:
                return
            if not live:
                time.sleep(min(left / 1e9, 0.005))
                continue
            for fd, _ in poller.poll(max(left / 1e6, 0.1)):
                live[fd].read()
                if not live[fd].open:
                    poller.unregister(fd)
                    del live[fd]

    def quit(self, timeout=5.0):
        """Presses `q` everywhere and insists on exit code 0."""
        for c in self.children:
            c.keep = True
            c.write(b"q")
        self.pump(
            time.monotonic_ns() + int(timeout * 1e9),
            lambda: all([c.reap() for c in self.children]) and not any(c.open for c in self.children),
        )
        for c in self.children:
            if not c.reap():
                raise BenchError(f"{c.name}: still running {timeout:g} s after 'q'")
            code = os.waitstatus_to_exitcode(c.status)
            if code != 0:
                raise BenchError(f"{c.name}: exit code {code}; output ends with {tail_text(c)!r}")


def tail_text(c):
    return ANSI.sub(b"", c.recent).decode("utf-8", "replace")[-300:]


def check_alive(runner, when):
    for c in runner.children:
        if c.reap():
            runner.pump(time.monotonic_ns() + 200_000_000)
            code = os.waitstatus_to_exitcode(c.status)
            raise BenchError(f"{c.name}: ended during {when} with code {code}; output ends with {tail_text(c)!r}")


def cpu_ns(pid):
    """CPU time of every thread, ended ones included, from the scheduler's nanosecond clock."""
    try:
        return time.clock_gettime_ns((~pid << 3) | 2)
    except OSError:
        total = 0
        for path in Path(f"/proc/{pid}/task").glob("*/schedstat"):
            with contextlib.suppress(OSError):
                total += int(path.read_text().split()[0])
        return total


def counters(c):
    now, cpu = time.monotonic_ns(), cpu_ns(c.pid)
    stat = Path(f"/proc/{c.pid}/stat").read_text().rpartition(")")[2].split()
    switches = {"voluntary_ctxt_switches": 0, "nonvoluntary_ctxt_switches": 0}
    for task in Path(f"/proc/{c.pid}/task").iterdir():
        with contextlib.suppress(OSError):
            for line in (task / "status").read_text().splitlines():
                key, _, value = line.partition(":")
                if key in switches:
                    switches[key] += int(value)
    return {
        "at": now,
        "cpu": cpu,
        "faults": int(stat[7]),
        "user": int(stat[11]),
        "sys": int(stat[12]),
        "threads": int(stat[17]),
        "vol": switches["voluntary_ctxt_switches"],
        "invol": switches["nonvoluntary_ctxt_switches"],
        "bytes": c.count,
    }


def memory(c):
    found = {}
    for name in ("smaps_rollup", "status"):
        for line in Path(f"/proc/{c.pid}/{name}").read_text().splitlines():
            parts = line.split()
            if len(parts) == 3 and parts[2] == "kB":
                found[parts[0]] = int(parts[1]) / 1024
    keys = {"rss_mib": "Rss:", "pss_mib": "Pss:", "dirty_mib": "Private_Dirty:", "anon_mib": "Anonymous:"}
    result = {k: found[v] for k, v in keys.items()}
    # Not ru_maxrss: that one starts from the size of this script's fork.
    result["peak_mib"] = found["VmHWM:"]
    return result


def measure(runner, bins, order, scenario, warmup, duration):
    """One steady-state repeat: every binary at once. Answers metrics by name."""
    with runner:
        for name in order:
            runner.launch(name, bins[name], scenario.args(), scenario.size)
        children = list(runner.children)
        begin = time.monotonic_ns()
        runner.pump(begin + int(warmup * 1e9))
        check_alive(runner, "warm-up")
        for c in children:
            c.keep = False
        before = {c.name: counters(c) for c in children}
        samples = {c.name: [] for c in children}
        start = time.monotonic_ns()
        end = start + int(duration * 1e9)
        next_memory = start + 500_000_000
        step = int(1e9 / scenario.keys) if scenario.keys else 0
        next_key = start + step if step else end
        sent = 0
        while (now := time.monotonic_ns()) < end:
            if now >= next_memory:
                check_alive(runner, "the measurement")
                for c in children:
                    samples[c.name].append(memory(c))
                next_memory += 1_000_000_000
            if step and now >= next_key:
                # Ten rows down, then ten back up.
                for c in children:
                    c.write(b"\x1b[B" if sent // 10 % 2 == 0 else b"\x1b[A")
                sent += 1
                next_key += step
            runner.pump(min(end, next_memory, next_key))
        check_alive(runner, "the measurement")
        after = {c.name: counters(c) for c in children}
        for c in children:
            samples[c.name].append(memory(c))
        runner.quit()
        results = {}
        for c in children:
            a, b = before[c.name], after[c.name]
            seconds = (b["at"] - a["at"]) / 1e9
            rate = lambda key, a=a, b=b, seconds=seconds: (b[key] - a[key]) / seconds
            mem = samples[c.name]
            result = {k: statistics.median(m[k] for m in mem) for k in mem[0]}
            result["peak_mib"] = mem[-1]["peak_mib"]
            result.update(
                cpu_ms_s=rate("cpu") / 1e6,
                user_ms_s=rate("user") * 1e3 / TICK,
                sys_ms_s=rate("sys") * 1e3 / TICK,
                threads=b["threads"],
                vol_s=rate("vol"),
                invol_s=rate("invol"),
                faults_s=rate("faults"),
                bytes_s=rate("bytes"),
            )
            debug = debug_line(c.output())
            if not debug:
                raise BenchError(f"{c.name}: no --debug line in {tail_text(c)!r}")
            result["frames"], result["mean_draw_us"] = debug["frames"], debug["mean_draw_us"]
            results[c.name] = result
        return results


def startup(runner, name, program, scenario, hold):
    """One launch on an otherwise quiet harness, held long enough for the first samples."""
    with runner:
        c = runner.launch(name, program, scenario.args(), scenario.size)
        runner.pump(c.started + int(hold * 1e9))
        if not c.first_byte:
            runner.pump(c.started + int(5e9), lambda: c.first_byte)
        if not c.first_byte:
            raise BenchError(f"{name}: no output within 5 s")
        shown = list(c.chunks)
        runner.quit()
        result = {"first_byte_ms": (c.first_byte - c.started) / 1e6, "cpu_ms": c.cpu_s * 1e3}
        end = first_frame_offset(b"".join(data for _, data in shown), *scenario.size)
        result["first_frame_ms"] = None
        if end is not None:
            for at, data in shown:
                end -= len(data)
                if end <= 0:
                    result["first_frame_ms"] = (at - c.started) / 1e6
                    break
        debug = debug_line(c.output())
        if not debug:
            raise BenchError(f"{name}: no --debug line in {tail_text(c)!r}")
        result.update({k: v for k, v in debug.items() if k.startswith("app_")})
        return result


def spread(values, digits):
    values = [v for v in values if v is not None]
    if not values:
        return "n/a"
    mid, low, high = statistics.median(values), min(values), max(values)
    text = f"{mid:,.{digits}f}"
    if low != high:
        text += f" ({low:,.{digits}f}–{high:,.{digits}f})"
    return text


def paired(runs, name, base, key):
    return [
        r[name][key] / r[base][key]
        for r in runs
        if r[name].get(key) is not None and r[base].get(key)
    ]


def table(runs, names, metrics):
    base = names[0]
    head = ["Metric", *names, *(f"{n} / {base}" for n in names[1:])]
    lines = ["| " + " | ".join(head) + " |", "|---" + "|---:" * (len(head) - 1) + "|"]
    for key, label, digits in metrics:
        cells = [label] + [spread([r[n].get(key) for r in runs], digits) for n in names]
        cells += [spread(paired(runs, n, base, key), 2) for n in names[1:]]
        lines.append("| " + " | ".join(cells) + " |")
    return "\n".join(lines)


def named_binaries(specs, work):
    bins = {}
    if not specs:
        specs = [f"{name}={path}" for name, path in DEFAULTS.items()]
    if len(specs) < 2:
        raise BenchError("give at least two binaries, or none for the defaults")
    for spec in specs:
        name, eq, path = spec.partition("=")
        if not eq:
            name, path = Path(spec).name, spec
        path = Path(path).resolve()
        package = (path / "__main__.py").is_file()
        if not package and (not os.access(path, os.X_OK) or not path.is_file()):
            raise BenchError(f"no executable at {path}; build it first")
        unique, n = name, 2
        while unique in bins:
            unique, n = f"{name}#{n}", n + 1
        program = Path(sys.executable).resolve() if package else path
        # Every process of one file shares its pages, so another running copy would lower PSS.
        copy = work / f"bin-{len(bins)}"
        shutil.copy2(program, copy)
        # Pages of a file not yet written back would count as private dirty memory.
        fd = os.open(copy, os.O_RDONLY)
        os.fsync(fd)
        os.close(fd)
        if package:
            # A copied interpreter cannot find its library by itself.
            env = {"PYTHONHOME": sys.base_prefix, "PYTHONPATH": str(path.parent)}
            size = sum(p.stat().st_size for p in path.rglob("*.py"))
            bins[unique] = Program(path, (str(copy), "-m", path.name), env, size)
        else:
            bins[unique] = Program(path, (str(copy),), {}, path.stat().st_size)
    return bins


def host():
    cpu = "unknown CPU"
    with contextlib.suppress(OSError):
        cpu = re.search(r"model name\s*:\s*(.+)", Path("/proc/cpuinfo").read_text())[1]
    return {
        "cpu": cpu,
        "cores": os.cpu_count(),
        "kernel": platform.release(),
        "load": os.getloadavg(),
        "processes": sum(p.name.isdigit() for p in Path("/proc").iterdir()),
    }


def positive(text):
    value = float(text)
    if not value > 0:
        raise argparse.ArgumentTypeError("must be above 0")
    return value


def arguments():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("binaries", nargs="*", metavar="[NAME=]PATH", help="default: the Rust and Blood release builds and the Python app")
    known = "; ".join(f"{k}: {s.about}" for k, s in SCENARIOS.items())
    parser.add_argument("-s", "--scenario", action="append", choices=[*SCENARIOS, "startup"], help=f"repeatable; default: all. {known}; startup: launch times")
    parser.add_argument("-d", "--duration", type=positive, default=20.0, help="measured seconds per repeat (%(default)s); use whole multiples of the interval")
    parser.add_argument("-r", "--repeat", type=int, default=4, help="repeats per scenario (%(default)s); an even number balances launch order")
    parser.add_argument("--warmup", type=positive, default=3.0, help="seconds before measuring (%(default)s)")
    parser.add_argument("--startup-repeat", type=int, default=30, help="launches per binary (%(default)s)")
    parser.add_argument("--startup-hold", type=positive, default=1.0, help="seconds each startup launch stays open (%(default)s)")
    parser.add_argument("--key-rate", type=positive, default=20.0, help="keys per second in the input scenario (%(default)s)")
    parser.add_argument("--json", metavar="FILE", help="also write every raw result ('-' prints JSON instead of the tables)")
    parser.add_argument("--work-dir", type=Path, default=HERE, help="where the temporary config directory goes (%(default)s)")
    args = parser.parse_args()
    if args.repeat < 1 or args.startup_repeat < 1:
        parser.error("repeats must be at least 1")
    return args


def interrupted(number, _frame):
    raise SystemExit(128 + number)


def bench(args, work):
    say = lambda text: print(text, file=sys.stderr, flush=True)
    bins = named_binaries(args.binaries, work)
    names = list(bins)
    chosen = list(dict.fromkeys(args.scenario or ["startup", *SCENARIOS]))
    runner = Runner(work)
    report = {
        "host": host(),
        "binaries": {n: {"path": str(p.source), "bytes": p.bytes} for n, p in bins.items()},
        "settings": {k: getattr(args, k) for k in ("duration", "warmup", "repeat", "startup_repeat", "startup_hold", "key_rate")},
        "scenarios": {},
    }
    h = report["host"]
    sections = [
        f"{h['cpu']}, {h['cores']} threads, Linux {h['kernel']}, load {h['load'][0]:.1f}, {h['processes']} processes. "
        f"Median (min–max); ratios are paired within each repeat.\n\n"
        + "\n".join(f"- {n}: {b['bytes'] / 1024:,.0f} KiB on disk" for n, b in report["binaries"].items())
    ]
    for key in chosen:
        runs = []
        if key == "startup":
            scenario, metrics = SCENARIOS["idle"], STARTUP
            title = f"startup: {scenario.about}, {args.startup_repeat} launches each"
            say(title)
            for name in names:
                startup(runner, name, bins[name], scenario, args.startup_hold)
            for i in range(args.startup_repeat):
                turn = i % len(names)
                runs.append({n: startup(runner, n, bins[n], scenario, args.startup_hold) for n in names[turn:] + names[:turn]})
        else:
            scenario, metrics = SCENARIOS[key], STEADY
            if scenario.keys:
                scenario = Scenario(scenario.about, scenario.interval, scenario.size, scenario.gpu, args.key_rate)
            title = f"{key}: {scenario.about}" + (f" at {scenario.keys:g}/s" if scenario.keys else "")
            title += f", {args.repeat} x {args.duration:g} s"
            for i in range(args.repeat):
                say(f"{title} ({i + 1}/{args.repeat})")
                turn = i % len(names)
                runs.append(measure(runner, bins, names[turn:] + names[:turn], scenario, args.warmup, args.duration))
        report["scenarios"][key] = {"title": title, "runs": runs}
        sections.append(f"### {title}\n\n{table(runs, names, metrics)}")
    text = json.dumps(report, indent=2) + "\n"
    if args.json == "-":
        print(text, end="")
        return
    print("\n\n".join(sections))
    if args.json:
        Path(args.json).write_text(text)


def main():
    args = arguments()
    for sig in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, interrupted)
    try:
        with tempfile.TemporaryDirectory(prefix=".compare-", dir=args.work_dir) as work:
            bench(args, Path(work))
    except (BenchError, ProcessLookupError, FileNotFoundError) as err:
        print(f"compare.py: {err}", file=sys.stderr)
        return 1
    except KeyboardInterrupt:
        return 130
    return 0


if __name__ == "__main__":
    sys.exit(main())
