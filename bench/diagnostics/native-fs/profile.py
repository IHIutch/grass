"""Profile the pinned native import graphs with the three CLIs in WORK."""
import csv
import hashlib
import os
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path
from statistics import median

PHASES = "Other Resolve Candidates Canonical List Metadata Read Lex Parse".split()


def compile_file(binary, args, trace=False):
    env = os.environ.copy()
    env.pop("GRASS_TRACE_PATHS", None)
    if trace:
        env["GRASS_TRACE_PATHS"] = "1"
    result = subprocess.run(
        [binary, *args, "--style=expanded", "--no-source-map"],
        capture_output=True, check=True, env=env,
    )
    diagnostics = bytearray()
    paths = defaultdict(Counter)
    phases = {}
    for line in result.stderr.splitlines(keepends=True):
        if line.startswith(b"fs-path\t"):
            _, event, path = line.decode().removesuffix("\n").split("\t", 2)
            paths[path][event] += 1
        elif line.startswith(b"fs-phase\t"):
            _, name, *values = line.split()
            phases[name.decode()] = tuple(map(int, values))
        else:
            diagnostics.extend(line)
    return (result.stdout, diagnostics), paths, phases


def report_paths(output, paths):
    totals = Counter()
    listings = Counter()
    for path, counts in paths.items():
        totals.update(counts)
        if counts["read_dir"] != counts["listing_miss"]:
            raise ValueError(f"listing mismatch for {path}")
        if counts["read_dir"]:
            kind = "unavailable" if counts["unavailable"] else "listed"
            listings[kind, counts["listing_hit"]] += 1
    if totals["read"] != totals["parsed_miss"] + 1 or not totals["read_dir"]:
        raise ValueError("expected one entry and a read per uncached import")
    print("Events", dict(totals))
    print("Directory counts by status and hits", sorted(listings.items()))
    with output.open("w", newline="") as file:
        writer = csv.DictWriter(file, ["path", *sorted(totals)], restval=0, lineterminator="\n")
        writer.writeheader()
        for path in sorted(paths):
            writer.writerow({"path": path, **paths[path]})


def profile(work, name, args):
    print(name)
    reference, paths, phases = compile_file(work / "plain", args)
    if phases or paths:
        raise ValueError("expected an uninstrumented control")
    for label, data in zip(("CSS", "diagnostics"), reference):
        print(label, len(data), hashlib.sha256(data).hexdigest())

    def checked(binary, trace=False):
        output, paths, phases = compile_file(work / binary, args, trace)
        if output != reference:
            raise ValueError(f"{binary} changed CSS or diagnostics for {name}")
        if set(phases) != {*PHASES, "Empty"} or bool(paths) != trace:
            raise ValueError(f"missing or unexpected probes in {binary}")
        return paths, phases

    paths, _ = checked("timed", trace=True)
    report_paths(work / f"{name}-paths.csv", paths)
    _, allocations = checked("counted")
    if not allocations["Candidates"][3]:
        raise ValueError("expected candidate allocation counts")

    samples = defaultdict(list)
    with (work / f"{name}-samples.csv").open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(["run", "phase", "cpu_ns", "wall_ns", "intervals"])
        for run in range(-1, 16):  # two warmups, fifteen fresh processes
            _, phases = checked("timed")
            if run <= 0:
                continue
            cpu, wall, n, _, _ = phases["Empty"]
            for phase, (c, w, intervals, calls, _) in phases.items():
                if calls:
                    raise ValueError("allocation tracking enabled during timing")
                writer.writerow([run, phase, c, w, intervals])
                if phase != "Empty":
                    samples[phase].append((c - cpu * intervals / n, w - wall * intervals / n))

    print("Phase, median CPU ms, median wall ms, allocation calls, bytes")
    for phase in PHASES:
        cpu, wall = map(median, zip(*samples[phase]))
        print(phase, round(cpu / 1e6, 3), round(wall / 1e6, 3), *allocations[phase][3:])


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    entry = work / "entry/input.scss"
    entry.parent.mkdir()
    entry.write_text('@use "uswds";\n')
    fixtures = Path("bench/fixtures/fetched").resolve()
    profile(work, "uswds", [entry, "-I", fixtures / "uswds/packages"])
    scss = fixtures / "bootstrap/scss"
    profile(work, "bootstrap", [scss / "bootstrap.scss", "-I", scss])
