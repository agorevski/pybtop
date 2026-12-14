"""Per-process data from /proc/<pid>/{stat,cmdline} and owner lookup."""

from __future__ import annotations

import ctypes
import errno
import os
import pwd
import time
from dataclasses import dataclass, field, replace

from ..textsafe import printable
from .cpu import read_uptime_seconds

SYS_PIDFD_OPEN = 434

PROC = "/proc"
PAGE_SIZE = os.sysconf("SC_PAGE_SIZE") if hasattr(os, "sysconf") else 4096
CLK_TCK = os.sysconf("SC_CLK_TCK") if hasattr(os, "sysconf") else 100

# Process state letters as btop 1.3.0 expands them in its detail panel.
STATE_NAMES = {
    "R": "Running", "S": "Sleeping", "D": "Waiting", "Z": "Zombie", "T": "Stopped", "t": "Tracing",
    "X": "Dead", "x": "Dead", "K": "Wakekill", "W": "Unknown", "P": "Parked",
}


@dataclass
class ProcessInfo:
    pid: int
    ppid: int
    name: str  # comm, as shown by the kernel
    state: str
    threads: int
    utime: int  # clock ticks
    stime: int
    start_ticks: int
    rss_bytes: int
    nice: int = 0
    uid: int = -1
    command: str = ""
    user: str = ""
    kernel_thread: bool = False
    # Derived per refresh:
    cpu_percent: float = 0.0
    cpu_cumulative: float = 0.0  # CPU ticks over lifetime ticks, btop's cpu_c (used by "cpu lazy")
    mem_percent: float = 0.0
    children: list[int] = field(default_factory=list)
    prefix: str = ""  # tree-view prefix, set by tree_order

    @property
    def cpu_ticks(self) -> int:
        return self.utime + self.stime


def parse_stat(pid: int, text: str) -> ProcessInfo | None:
    """Parse /proc/<pid>/stat. The comm field may contain spaces and parentheses, so split on the last ')'."""
    open_paren = text.find("(")
    close_paren = text.rfind(")")
    if open_paren < 0 or close_paren < 0 or close_paren < open_paren:
        return None
    name = printable(text[open_paren + 1 : close_paren])
    rest = text[close_paren + 2 :].split()
    if len(rest) < 22:
        return None
    # rest[0] is field 3 (state); field N lives at rest[N - 3].
    try:
        return ProcessInfo(
            pid=pid,
            ppid=int(rest[1]),
            name=name,
            state=rest[0],
            utime=int(rest[11]),
            stime=int(rest[12]),
            threads=int(rest[17]),
            nice=int(rest[16]),
            start_ticks=int(rest[19]),
            rss_bytes=int(rest[21]) * PAGE_SIZE,
        )
    except ValueError:
        return None


def read_start_ticks(pid: int, proc_root: str = PROC) -> int | None:
    """Start time (field 22 of /proc/<pid>/stat, in clock ticks since boot), or None if unreadable.

    Together with the PID this identifies a process instance: a reused PID gets a new start time.
    """
    try:
        with open(os.path.join(proc_root, str(pid), "stat"), encoding="utf-8", errors="replace") as fh:
            info = parse_stat(pid, fh.read())
    except OSError:
        return None
    return info.start_ticks if info is not None else None


def open_pidfd(pid: int) -> int:
    """File descriptor that names the process currently at `pid` (Linux 5.3+; syscall 434).

    Python here lacks os.pidfd_open, so the syscall is made directly. The fd keeps referring to
    that process even if it exits and its PID is reused. Raises ProcessLookupError when the PID
    is gone and OSError(ENOSYS) when the kernel has no pidfd support.
    """
    libc = ctypes.CDLL(None, use_errno=True)
    fd = libc.syscall(SYS_PIDFD_OPEN, pid, 0)
    if fd < 0:
        code = ctypes.get_errno()
        if code == errno.ESRCH:
            raise ProcessLookupError(code, os.strerror(code))
        raise OSError(code, os.strerror(code))
    return fd


def read_command(pid: int) -> str:
    try:
        with open(os.path.join(PROC, str(pid), "cmdline"), "rb") as fh:
            raw = fh.read()
    except OSError:
        return ""
    return printable(raw.replace(b"\0", b" ").decode("utf-8", errors="replace")).strip()


def read_io(pid: int) -> tuple[int, int] | None:
    """Bytes read and written from /proc/<pid>/io, or None when the file is not readable."""
    values: dict[str, int] = {}
    try:
        with open(os.path.join(PROC, str(pid), "io"), encoding="ascii", errors="replace") as fh:
            for line in fh:
                key, _, value = line.partition(":")
                if key in ("read_bytes", "write_bytes"):
                    values[key] = int(value)
    except (OSError, ValueError):
        return None
    if len(values) < 2:
        return None
    return values["read_bytes"], values["write_bytes"]


def user_name(uid: int) -> str:
    try:
        return pwd.getpwuid(uid).pw_name
    except (KeyError, OverflowError):
        return str(uid)


def list_pids() -> list[int]:
    try:
        return [int(p) for p in os.listdir(PROC) if p.isdigit()]
    except OSError:
        return []


def read_process(pid: int, users: dict[int, str] | None = None) -> ProcessInfo | None:
    base = os.path.join(PROC, str(pid))
    try:
        with open(os.path.join(base, "stat"), encoding="utf-8", errors="replace") as fh:
            info = parse_stat(pid, fh.read())
        owner_uid = os.stat(base).st_uid
    except OSError:
        return None
    if info is None:
        return None
    info.uid = owner_uid
    if users is not None and owner_uid in users:
        info.user = users[owner_uid]
    else:
        info.user = user_name(owner_uid)
        if users is not None:
            users[owner_uid] = info.user
    info.command = read_command(pid)
    # Kernel threads have an empty cmdline and a zero RSS in the common case.
    info.kernel_thread = info.command == "" and info.rss_bytes == 0
    return info


class ProcessSampler:
    """Builds the process table and turns tick deltas into per-process CPU and memory percentages."""

    def __init__(self, total_memory: int) -> None:
        self.total_memory = total_memory
        self._prev_ticks: dict[tuple[int, int], int] = {}
        self._prev_time: float | None = None

    def sample(self, per_core: bool = False, now: float | None = None) -> list[ProcessInfo]:
        now = time.monotonic() if now is None else now
        uptime = read_uptime_seconds()
        elapsed = (now - self._prev_time) if self._prev_time is not None else 0.0
        cores = os.cpu_count() or 1
        procs: list[ProcessInfo] = []
        users: dict[int, str] = {}
        ticks_now: dict[tuple[int, int], int] = {}
        for pid in list_pids():
            info = read_process(pid, users)
            if info is None:
                continue
            identity = (info.pid, info.start_ticks)
            ticks = info.cpu_ticks
            ticks_now[identity] = ticks
            prev = self._prev_ticks.get(identity)
            if prev is not None and elapsed > 0:
                pct = 100.0 * (ticks - prev) / (elapsed * CLK_TCK)
                info.cpu_percent = max(0.0, pct if per_core else pct / cores)
            info.cpu_cumulative = ticks / max(1.0, uptime * CLK_TCK - info.start_ticks)
            info.mem_percent = 100.0 * info.rss_bytes / self.total_memory if self.total_memory else 0.0
            procs.append(info)
        self._prev_ticks = ticks_now
        self._prev_time = now
        return procs


SORT_KEYS = ("pid", "program", "arguments", "threads", "user", "memory", "cpu lazy", "cpu direct")

LAZY_THRESHOLD = 30.0  # btop's proc_sorter: processes above this % are pushed to the front
LAZY_MAX_MOVES = 10


_SORT_KEY_FUNCS = {
    "pid": (lambda p: p.pid, False),
    "program": (lambda p: p.name.lower(), False),
    "arguments": (lambda p: (p.command or p.name).lower(), False),
    "threads": (lambda p: p.threads, True),
    "user": (lambda p: p.user.lower(), False),
    "memory": (lambda p: p.rss_bytes, True),
    "cpu direct": (lambda p: p.cpu_percent, True),
}


def sort_processes(procs: list[ProcessInfo], key: str, reverse: bool = False) -> list[ProcessInfo]:
    """Order processes by a sort key. Numeric keys default to descending; text and pid to ascending."""
    if key not in _SORT_KEY_FUNCS:
        key = "cpu lazy"
    if key == "cpu lazy":
        return _sort_cpu_lazy(procs, reverse)
    func, descending = _SORT_KEY_FUNCS[key]
    return sorted(procs, key=func, reverse=descending != reverse)


def _sort_cpu_lazy(procs: list[ProcessInfo], reverse: bool) -> list[ProcessInfo]:
    """btop's "cpu lazy": order by lifetime CPU, then move busy processes forward (btop_shared.cpp proc_sorter).

    The push only applies in the normal (not reversed) order. A process above the threshold is moved to the
    first position after the leading busy processes, at most LAZY_MAX_MOVES times per refresh.
    """
    ordered = sorted(procs, key=lambda p: p.cpu_cumulative, reverse=not reverse)
    if reverse:
        return ordered
    top_max, target, offset, moves = 10.0, 30.0, 0, 0
    for i in range(len(ordered)):
        if i <= 5 and ordered[i].cpu_percent > top_max:
            top_max = ordered[i].cpu_percent
        elif i == 6:
            target = top_max if top_max > LAZY_THRESHOLD else 10.0
        if i == offset and ordered[i].cpu_percent > LAZY_THRESHOLD:
            offset += 1
        elif ordered[i].cpu_percent > target:
            ordered.insert(offset, ordered.pop(i))
            moves += 1
            if moves > LAZY_MAX_MOVES:
                break
    return ordered


def filter_processes(procs: list[ProcessInfo], text: str, hide_kernel: bool = False) -> list[ProcessInfo]:
    needle = text.lower()
    numeric = needle.isdigit()
    out = []
    for proc in procs:
        if hide_kernel and proc.kernel_thread:
            continue
        if needle and not (
            (numeric and needle in str(proc.pid))
            or needle in proc.name.lower()
            or needle in proc.user.lower()
            or needle in proc.command.lower()
        ):
            continue
        out.append(proc)
    return out


def tree_order(
    procs: list[ProcessInfo], collapsed: set[int] | frozenset[int] = frozenset()
) -> list[tuple[ProcessInfo, int]]:
    """Depth-first ordering by parent pid. Returns (process, depth) pairs and sets each prefix.

    As in btop, a pid in `collapsed` hides its subtree and its row shows the summed CPU, memory and
    threads of that subtree; collapsed and parent rows carry a '[+]─' or '[-]─' marker.
    """
    by_pid = {p.pid: p for p in procs}
    children: dict[int, list[ProcessInfo]] = {}
    roots: list[ProcessInfo] = []
    for proc in procs:
        if proc.ppid in by_pid and proc.ppid != proc.pid:
            children.setdefault(proc.ppid, []).append(proc)
        else:
            roots.append(proc)
    ordered: list[tuple[ProcessInfo, int]] = []
    seen: set[int] = set()

    def walk(proc: ProcessInfo, depth: int, last: bool) -> None:
        if proc.pid in seen:
            return
        seen.add(proc.pid)
        kids = sorted(children.get(proc.pid, []), key=lambda c: c.pid)
        shown = proc
        if kids and proc.pid in collapsed:
            shown = _with_subtree_totals(proc, children)
        if kids:
            marker = "[+]─" if proc.pid in collapsed else "[-]─"
        else:
            marker = " └─ " if last else " ├─ "
        shown.prefix = " │ " * depth + marker
        ordered.append((shown, depth))
        if proc.pid in collapsed:
            return
        for index, child in enumerate(kids):
            walk(child, depth + 1, index == len(kids) - 1)

    for root in sorted(roots, key=lambda p: p.pid):
        walk(root, 0, False)
    return ordered


def _with_subtree_totals(proc: ProcessInfo, children: dict[int, list[ProcessInfo]]) -> ProcessInfo:
    """Copy of `proc` whose CPU, memory and thread counts include every descendant (the originals stay intact)."""
    descendants: list[ProcessInfo] = []
    stack = list(children.get(proc.pid, []))
    while stack:
        child = stack.pop()
        descendants.append(child)
        stack.extend(children.get(child.pid, []))
    return replace(
        proc,
        cpu_percent=proc.cpu_percent + sum(c.cpu_percent for c in descendants),
        rss_bytes=proc.rss_bytes + sum(c.rss_bytes for c in descendants),
        mem_percent=proc.mem_percent + sum(c.mem_percent for c in descendants),
        threads=proc.threads + sum(c.threads for c in descendants),
    )
