#!/usr/bin/env python3
"""Time two commands on the same work and compare them.

    bench.py [-n RUNS] [--warmup N] [--shell] [--json] -- NAME CMD [-- NAME CMD ...]

Each command runs RUNS times after the warm-up runs. For each it prints the
median and min wall time and the peak resident memory of any single run,
read from memory.peak of a fresh cgroup per run (systemd user delegation); without one, memory is left out. Output and exit status are not
compared here; scripts/compare.sh does that.
"""
import argparse
import json
import os
import shlex
import subprocess
import statistics
import sys
import time


def cgroup_root():
    """A cgroup we may create children in: systemd's delegated app.slice for
    this user. memory.peak in a fresh child cgroup gives the exact peak of one
    run; getrusage can't, since a forked child starts out counting the
    parent's pages."""
    root = f"/sys/fs/cgroup/user.slice/user-{os.getuid()}.slice/user@{os.getuid()}.service/app.slice"
    try:
        with open(os.path.join(root, "cgroup.subtree_control")) as f:
            if "memory" in f.read().split() and os.access(root, os.W_OK):
                return root
    except OSError:
        pass
    return None


CG = cgroup_root()


def run_once(cmd, shell):
    argv = ["/bin/sh", "-c", cmd] if shell else cmd
    cg = None
    if CG:
        cg = os.path.join(CG, f"bench-{os.getpid()}-{time.monotonic_ns()}")
        os.mkdir(cg)

    def enter():
        if cg:
            with open(os.path.join(cg, "cgroup.procs"), "w") as f:
                f.write("0")

    t0 = time.perf_counter()
    p = subprocess.run(argv, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                       preexec_fn=enter)
    dt = time.perf_counter() - t0
    peak = None
    if cg:
        with open(os.path.join(cg, "memory.peak")) as f:
            peak = int(f.read()) // 1024
        os.rmdir(cg)
    return [dt, peak, p.returncode]


def in_user_tree():
    with open("/proc/self/cgroup") as f:
        return "/user@" in f.read()


def main():
    # Moving a run into its own cgroup is only allowed inside the tree systemd
    # delegates to this user, so rerun under a user scope when we're outside it.
    if CG and not in_user_tree() and not os.environ.get("BENCH_SCOPED"):
        env = dict(os.environ, BENCH_SCOPED="1")
        os.execvpe("systemd-run", ["systemd-run", "--user", "--scope", "--quiet",
                                   sys.executable, *sys.argv], env)
    ap = argparse.ArgumentParser()
    ap.add_argument("-n", "--runs", type=int, default=10)
    ap.add_argument("--warmup", type=int, default=1)
    ap.add_argument("--shell", action="store_true", help="run each CMD with sh -c")
    ap.add_argument("--json", action="store_true")
    ap.add_argument("rest", nargs=argparse.REMAINDER)
    a = ap.parse_args()
    items, cur = [], []
    for tok in a.rest + ["--"]:
        if tok == "--":
            if cur:
                items.append((cur[0], cur[1] if a.shell else shlex.split(cur[1])))
            cur = []
        else:
            cur.append(tok)
    if not items:
        ap.error("give at least one NAME CMD pair after --")
    out = []
    for name, cmd in items:
        for _ in range(a.warmup):
            run_once(cmd, a.shell)
        runs = [run_once(cmd, a.shell) for _ in range(a.runs)]
        times = [r[0] for r in runs]
        out.append({
            "name": name,
            "median_s": statistics.median(times),
            "min_s": min(times),
            "max_rss_kib": max(r[1] for r in runs) if runs[0][1] is not None else None,
            "exit": sorted({r[2] for r in runs}),
        })
    if a.json:
        json.dump(out, sys.stdout, indent=2)
        print()
        return
    base = out[0]["median_s"]
    print(f"{'command':<16} {'median':>10} {'min':>10} {'peak RSS':>10}  relative")
    for o in out:
        rel = o["median_s"] / base if base else 0
        mem = f"{o['max_rss_kib']/1024:>8.1f}MB" if o["max_rss_kib"] is not None else f"{'n/a':>10}"
        print(f"{o['name']:<16} {o['median_s']*1000:>8.1f}ms {o['min_s']*1000:>8.1f}ms {mem}  {rel:.2f}x")


if __name__ == "__main__":
    main()
