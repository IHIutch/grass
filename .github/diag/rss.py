#!/usr/bin/env python3
"""PR #76 Linux RSS diagnostic: base vs candidate under identical settings."""
import hashlib, json, os, re, subprocess, sys, time, statistics

BINS = json.loads(os.environ["BINS"])          # {"base": path, "candidate": path, "base_sys": ..., "candidate_sys": ...}
PROJECTS = json.loads(os.environ["PROJECTS"])  # {"bootstrap": [cwd, entry, loadpaths...]}
ROUNDS = int(os.environ.get("ROUNDS", "8"))
OUT = os.environ["OUT"]
os.makedirs(OUT, exist_ok=True)

def args_for(p):
    cwd, entry, *paths = PROJECTS[p]
    a = [entry, "--style=expanded", "--no-source-map"]
    for x in paths: a += ["-I", x]
    if os.environ.get("QUIET") == "1": a.append("--quiet")  # compare.mjs passes --quiet
    return cwd, a

def timed(binary, project, env_extra):
    """Exactly the original measurement: /usr/bin/time -f %M (plus %R minor faults on a second line-free field)."""
    cwd, a = args_for(project)
    env = dict(os.environ); env.update(env_extra)
    tf = os.path.join(OUT, "time.txt")
    t0 = time.perf_counter()
    r = subprocess.run(["/usr/bin/time", "-f", "%M %R %F %e", "-o", tf, binary, *a], cwd=cwd, env=env,
                       capture_output=True)
    ms = (time.perf_counter() - t0) * 1000
    if r.returncode: raise SystemExit(f"{binary} {project} exit {r.returncode}: {r.stderr[-800:]}")
    maxrss_kb, minflt, majflt, _ = open(tf).read().split()
    return {"ms": ms, "rss": int(maxrss_kb) * 1024, "minflt": int(minflt), "majflt": int(majflt),
            "css": hashlib.sha256(r.stdout).hexdigest(), "stderr": r.stderr.decode(errors="replace")}

FIELDS = ["Rss", "Pss_Anon", "Pss_File", "Anonymous", "AnonHugePages", "Private_Dirty", "Private_Clean", "Shared_Clean"]
def polled(binary, project):
    """smaps_rollup sampled every ~1ms; max of each field (kB) + kernel ru_maxrss."""
    cwd, a = args_for(project)
    p = subprocess.Popen([binary, *a], cwd=cwd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    # drain stdout in a thread so the child never blocks
    import threading
    buf = []
    th = threading.Thread(target=lambda: buf.append(p.stdout.read())); th.start()
    mx = {f: 0 for f in FIELDS}; at_peak = {}
    path = f"/proc/{p.pid}/smaps_rollup"
    while True:
        pid, status, ru = os.wait4(p.pid, os.WNOHANG)
        if pid: break
        try: text = open(path).read()
        except Exception: continue
        cur = {}
        for line in text.splitlines():
            m = re.match(r"(\w+):\s+(\d+) kB", line)
            if m and m.group(1) in FIELDS: cur[m.group(1)] = int(m.group(2))
        if not cur: continue
        for f in FIELDS: mx[f] = max(mx[f], cur.get(f, 0))
        if cur.get("Rss", 0) >= mx["Rss"]: at_peak = cur
        time.sleep(0.001)
    th.join()
    return {"max": mx, "at_peak_rss": at_peak, "ru_maxrss": ru.ru_maxrss * 1024,
            "css": hashlib.sha256(buf[0]).hexdigest()}

def thp():
    out = {}
    for k in ["enabled", "defrag", "khugepaged/defrag"]:
        try: out[k] = open(f"/sys/kernel/mm/transparent_hugepage/{k}").read().strip()
        except Exception as e: out[k] = str(e)
    return out

def interleaved(mode, roles, env_extra, projects):
    rows = []
    for project in projects:
        for i in range(ROUNDS):
            order = roles if i % 2 == 0 else roles[::-1]
            for role in order:
                r = timed(BINS[role], project, env_extra)
                stats = r.pop("stderr")
                if i == 0 and stats:
                    open(os.path.join(OUT, f"stats-{os.environ.get('LABEL', mode)}-{project}-{role}.txt"), "w").write(stats)
                rows.append({"mode": mode, "project": project, "round": i, "role": role, **r})
    return rows

def main():
    mode = sys.argv[1]
    label = os.environ.get("LABEL", mode)
    projects = list(PROJECTS)
    rows = []
    meta = {"mode": mode, "label": label, "bins": BINS, "projects": PROJECTS, "quiet": os.environ.get("QUIET"), "thp": thp(), "uname": os.uname()._asdict() if hasattr(os.uname(), "_asdict") else list(os.uname())}
    if mode == "poll":
        for project in projects:
            for i in range(ROUNDS):
                for role in (["base", "candidate"] if i % 2 == 0 else ["candidate", "base"]):
                    rows.append({"mode": mode, "project": project, "round": i, "role": role, **polled(BINS[role], project)})
    elif mode.startswith("sys"):
        rows = interleaved(mode, ["base_sys", "candidate_sys"], {}, projects)
    else:
        env = {"plain": {}, "plain2": {}, "thp_never": {},
               "stats": {"MIMALLOC_SHOW_STATS": "1"},
               "nolarge": {"MIMALLOC_ALLOW_LARGE_OS_PAGES": "0"},
               "nothp": {"MIMALLOC_ALLOW_THP": "0"},
               "nothp_stats": {"MIMALLOC_ALLOW_THP": "0", "MIMALLOC_SHOW_STATS": "1"},
               "purge0": {"MIMALLOC_PURGE_DELAY": "0"},
               "plain3": {},
               }[mode]
        rows = interleaved(mode, ["base", "candidate"], env, projects)
    json.dump({"meta": meta, "rows": rows}, open(os.path.join(OUT, f"{label}.json"), "w"), indent=1)
    # quick summary
    for project in projects:
        def med(role, key):
            v = [r[key] if key in r else r["max"][key] for r in rows if r["project"] == project and r["role"].startswith(role)]
            return statistics.median(v) if v else None
        if mode == "poll":
            for k in FIELDS:
                b, c = med("base", k), med("candidate", k)
                print(f"{label:14} {project:10} {k:14} base {b:>10} kB cand {c:>10} kB  diff {c-b:>8} kB")
            b, c = med("base", "ru_maxrss"), med("candidate", "ru_maxrss")
            print(f"{label:14} {project:10} ru_maxrss      base {b:>10} cand {c:>10} diff {c-b:+} ({(c/b-1)*100:+.2f}%)")
        else:
            b, c = med("base", "rss"), med("candidate", "rss")
            bm, cm = med("base", "ms"), med("candidate", "ms")
            bf, cf = med("base", "minflt"), med("candidate", "minflt")
            print(f"{label:14} {project:10} rss base {b:>11.0f} cand {c:>11.0f} {(c/b-1)*100:+.2f}%  "
                  f"minflt {bf:.0f}->{cf:.0f}  ms {bm:.1f}->{cm:.1f} {(cm/bm-1)*100:+.2f}%")
        hashes = {r["css"] for r in rows if r["project"] == project}
        print(f"{label:14} {project:10} distinct CSS hashes across base+candidate: {len(hashes)}")

main()
