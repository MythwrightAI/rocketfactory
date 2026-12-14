"""Measures each build: cold (its output folder removed; Rust's crates come from the local cache, never the network)
and warm (one kernel's source touched), the artefact's size, and appends a row to trials/results/builds.jsonl.

  builds.py [lang/target ...]      e.g. rust/linux cpp/wasm; all known ones when none is given
Run it inside trials/bench/half.sh so every build has the same sixteen processors.
"""
import json, os, shutil, subprocess, sys, time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))  # the repository
T = os.path.join(ROOT, "trials")

# (folders removed for a cold build, build command, file touched for a warm one, artefacts whose sizes count)
BUILDS = {
    ("rust", "linux"): (["rust/target/x86-64-v3"], ["rust/build"], "rust/kernels/src/blur.rs", ["rust/target/x86-64-v3/release/rf-trial"]),
    ("cpp", "linux"): (["cpp/build-v3"], ["cpp/build"], "cpp/src/blur.cpp", ["cpp/build-v3/rf-trial"]),
    ("mojo", "linux"): (["mojo/build-v3"], ["mojo/build"], "mojo/src/rocket/blur.mojo", ["mojo/build-v3/rocket"]),
}

def extra():
    p = os.path.join(T, "bench/builds-extra.json")
    if os.path.exists(p):
        for k, v in json.load(open(p)).items():
            lang, target = k.split("/")
            BUILDS[(lang, target)] = tuple(v)

def run(cmd):
    # Leading NAME=value items are the build's environment, as a shell would read them.
    env = dict(os.environ)
    while cmd and "=" in cmd[0] and not cmd[0].startswith("/"):
        name, value = cmd[0].split("=", 1)
        env[name] = value
        cmd = cmd[1:]
    began = time.time()
    p = subprocess.run([os.path.join(T, cmd[0])] + cmd[1:], capture_output=True, text=True, cwd=T, env=env)
    return time.time() - began, p.returncode, (p.stdout + p.stderr)[-2000:]

def main():
    extra()
    want = [tuple(a.split("/")) for a in sys.argv[1:]] or list(BUILDS)
    os.makedirs(os.path.join(T, "logs"), exist_ok=True)
    for key in want:
        clean, cmd, touch, arts = BUILDS[key]
        for c in clean:
            shutil.rmtree(os.path.join(T, c), ignore_errors=True)
        cold, rc1, out1 = run(cmd)
        os.utime(os.path.join(T, touch))
        warm, rc2, out2 = run(cmd)
        sizes = {a: os.path.getsize(os.path.join(T, a)) for a in arts if os.path.exists(os.path.join(T, a))}
        stamp = time.strftime("%Y%m%d-%H%M%S")
        log = f"trials/logs/{stamp}-build-{key[0]}-{key[1]}.log"
        open(os.path.join(ROOT, log), "w").write(f"cold {cold:.1f}s exit {rc1}\n{out1}\nwarm {warm:.1f}s exit {rc2}\n{out2}\n")
        commit = subprocess.run(["git", "-C", ROOT, "rev-parse", "--short", "HEAD"], capture_output=True, text=True).stdout.strip()
        row = {"language": key[0], "target": key[1], "cold_s": round(cold, 1), "warm_s": round(warm, 1),
               "size_kb": round(sum(sizes.values()) / 1024), "sizes": sizes, "ok": rc1 == 0 and rc2 == 0,
               "cpus": len(os.sched_getaffinity(0)), "load": float(open("/proc/loadavg").read().split()[0]),
               "commit": commit, "when": stamp, "log": log}
        with open(os.path.join(T, "results/builds.jsonl"), "a") as f:
            f.write(json.dumps(row) + "\n")
        print(json.dumps({k: row[k] for k in ("language", "target", "cold_s", "warm_s", "size_kb", "ok")}), flush=True)

main()
