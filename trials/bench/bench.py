"""Measures kernels: each is run once with --reps (default 5) and the median of its timed runs kept.

  bench.py --lang rust --kernels composite,blur --size 8192 --threads 1,16 [--target linux|wasm|windows] [--reps 5]

Every run's whole output goes to trials/logs/, and its summary is appended to trials/results/runs.jsonl.
Run it inside trials/bench/half.sh for the Linux measures, so the processors and the cap are the same for all.
"""
import argparse, json, os, statistics, subprocess, sys, time

# RF_ROOT runs the trials of another checkout (a lane), whose logs and results it writes (this script's own by
# default); RF_GOLDEN is where the reference's outputs and scenes are (RF_ROOT's target/golden by default; from a
# lane, the main checkout's).
HERE = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))  # the repository, from trials/bench/
ROOT = os.environ.get("RF_ROOT") or HERE
GOLDEN = os.environ.get("RF_GOLDEN") or os.path.join(ROOT, "target/golden")

def commit():
    return subprocess.run(["git", "-C", ROOT, "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()

def main():
    a = argparse.ArgumentParser()
    a.add_argument("--lang", required=True)
    a.add_argument("--kernels", required=True)
    a.add_argument("--size", type=int, default=8192)
    a.add_argument("--threads", default="1,16")
    a.add_argument("--target", default="linux")
    a.add_argument("--reps", type=int, default=5)
    a.add_argument("--variant", default="x86-64-v3")
    a.add_argument("--notes", default="")
    o = a.parse_args()
    scene = f"{GOLDEN}/scene-{o.size}.bin"
    if not os.path.exists(scene):
        sys.exit(f"bench.py: no scene at {scene}; set RF_GOLDEN to the folder of the reference's outputs")
    runner = {"linux": "run", "wasm": "run-wasm", "windows": "run-windows"}[o.target]
    runner = os.path.join(ROOT, "trials", o.lang, runner)
    os.makedirs(os.path.join(ROOT, "trials/logs"), exist_ok=True)
    env = dict(os.environ)
    if o.variant == "native":
        env["CPU"] = "native"
    for kernel in o.kernels.split(","):
        for threads in [int(t) for t in o.threads.split(",")]:
            stamp = time.strftime("%Y%m%d-%H%M%S")
            log = f"trials/logs/{stamp}-{o.lang}-{kernel}-{o.target}-{o.size}-t{threads}.log"
            cmd = ["/usr/bin/time", "-f", "PEAK_KB %M", runner, kernel, "--size", str(o.size), "--threads", str(threads),
                   "--reps", str(o.reps), "--scene", scene]
            load = open("/proc/loadavg").read().split()[0]
            began = time.time()
            p = subprocess.run(cmd, capture_output=True, text=True, env=env)
            took = time.time() - began
            with open(os.path.join(ROOT, log), "w") as f:
                f.write(f"$ {' '.join(cmd)}\n# variant {o.variant}, load {load}, cpus {sorted(os.sched_getaffinity(0))}\n")
                f.write(p.stdout + p.stderr + f"# exit {p.returncode}, {took:.1f} s\n")
            ms, peak = [], None
            for line in (p.stdout + p.stderr).splitlines():
                if line.startswith("{") and '"ms"' in line:
                    ms.append(json.loads(line)["ms"])
                elif line.startswith("PEAK_KB"):
                    peak = round(int(line.split()[1]) / 1024)
            row = {
                "language": o.lang, "kernel": kernel, "target": o.target, "threads": threads, "size": o.size,
                "variant": o.variant, "median_ms": round(statistics.median(ms), 3) if ms else None, "reps_ms": ms,
                "peak_mb": peak if o.target != "windows" else None, "exit": p.returncode, "load": float(load),
                "cpus": len(os.sched_getaffinity(0)), "commit": commit(), "when": stamp, "log": log, "notes": o.notes,
            }
            with open(os.path.join(ROOT, "trials/results/runs.jsonl"), "a") as f:
                f.write(json.dumps(row) + "\n")
            print(json.dumps({k: row[k] for k in ("language", "kernel", "target", "threads", "median_ms", "peak_mb", "exit", "load")}), flush=True)

main()
