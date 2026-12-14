"""Says every measured run not yet said to the factory, as `rocketfactory.trial.ran` through trials/emit.sh.

Reads trials/results/runs.jsonl (timings), checks.jsonl (correctness), builds.jsonl (build time and size) and
faults.jsonl (sanitizer findings); remembers what it has said in target/emitted.txt, so it can be run again.
"""
import json, os, subprocess

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))  # the repository
RES = os.path.join(ROOT, "trials/results")

def rows(name):
    p = os.path.join(RES, name)
    return [json.loads(l) for l in open(p) if l.strip().startswith("{")] if os.path.exists(p) else []

checks = {}
for c in rows("checks.jsonl"):
    checks[(c["lang"], c["kernel"], c.get("target", "linux"))] = c["compare"].get("ok", False)
builds = {}
for b in rows("builds.jsonl"):
    builds[(b["language"], b["target"])] = b
faults = {}
for f in rows("faults.jsonl"):
    faults[(f["language"], f["kernel"])] = f["faults"]

done_path = os.path.join(ROOT, "target/emitted.txt")
done = set(open(done_path).read().split()) if os.path.exists(done_path) else set()
said = 0
for r in rows("runs.jsonl"):
    rid = f'{r["when"]}/{r["language"]}/{r["kernel"]}/{r["target"]}/{r["size"]}/{r["threads"]}/{r.get("variant", "")}'
    if rid in done or r.get("median_ms") is None:
        continue
    lang, kernel, target = r["language"], r["kernel"], r["target"]
    data = {
        "title": f'{lang} {kernel} {target} {r["size"]} {r["threads"]}t' + ("" if r.get("variant", "x86-64-v3") == "x86-64-v3" else f' {r["variant"]}'),
        "language": lang, "kernel": kernel, "target": target, "threads": r["threads"], "median_ms": r["median_ms"],
        "commit": r["commit"],
        "notes": f'size {r["size"]}, {r.get("variant", "x86-64-v3")}, median of {len(r["reps_ms"])}: {r["reps_ms"]}; load {r["load"]}; '
                 f'{r["cpus"]} cpus; log {r["log"]}' + (f'; {r["notes"]}' if r.get("notes") else ""),
    }
    if r.get("peak_mb") is not None:
        data["peak_mb"] = r["peak_mb"]
    if (lang, kernel, target) in checks:
        data["correct"] = checks[(lang, kernel, target)]
    b = builds.get((lang, target))
    if b:
        data["build_s"] = b["cold_s"]
        data["size_kb"] = b["size_kb"]
    if (lang, kernel) in faults:
        data["faults"] = faults[(lang, kernel)]
    out = subprocess.run([os.path.join(ROOT, "trials/emit.sh"), json.dumps(data)], capture_output=True, text=True)
    text = (out.stdout + out.stderr).strip()
    if "skipped" in text:
        print(text)
        break
    if out.returncode != 0:
        print(f"emit failed for {rid}: {text[:300]}")
        continue
    done.add(rid)
    said += 1
    with open(done_path, "a") as f:
        f.write(rid + "\n")
def say(rid, data):
    global said
    if rid in done:
        return True
    out = subprocess.run([os.path.join(ROOT, "trials/emit.sh"), json.dumps(data)], capture_output=True, text=True)
    text = (out.stdout + out.stderr).strip()
    if "skipped" in text or out.returncode != 0:
        print(f"emit failed for {rid}: {text[:300]}")
        return False
    done.add(rid)
    said += 1
    with open(done_path, "a") as f:
        f.write(rid + "\n")
    return True

# Each build measured: its cold time as build_s, the warm one in the notes.
for b in rows("builds.jsonl"):
    data = {"title": f'{b["language"]} build {b["target"]}', "language": b["language"], "kernel": "build",
            "target": b["target"], "build_s": b["cold_s"], "size_kb": b["size_kb"], "commit": b["commit"],
            "correct": b["ok"],
            "notes": f'cold {b["cold_s"]} s, warm {b.get("warm_s")} s; load {b["load"]}; {b.get("notes") or b.get("log") or ""}'}
    say(f'build/{b["when"]}/{b["language"]}/{b["target"]}', data)

# Each joining demo run: the kernel's median as the page or host measured it, and the comparison.
for j in rows("joins.jsonl"):
    r = j["result"]
    run = r.get("run") or {}
    ms = r.get("ms", run.get("ms"))
    threads = r.get("threads", run.get("threads"))
    extra = f'; first result after {r["firstResultMs"]} ms from opening the page' if "firstResultMs" in r else ""
    data = {"title": f'{j["lang"]} join {j["demo"]} {threads}t', "language": j["lang"], "kernel": f'join-{j["demo"]}',
            "target": "browser" if j["demo"] == "browser" else "desktop", "threads": threads, "commit": j["commit"],
            "correct": r.get("compare", {}).get("ok", False),
            "notes": f'blur 1024; load {j["load"]}{extra}; {r.get("note") or run.get("host", "")}'[:500]}
    if ms is not None:
        data["median_ms"] = round(ms, 3)
    say(f'join/{j["when"]}/{j["lang"]}/{j["demo"]}/{threads}', data)
print(f"said {said} runs")
