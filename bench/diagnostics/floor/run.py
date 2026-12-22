"""Times both sides of the bracket. Run it with nothing else running.

    CORPUS_CACHE=... python3 run.py <binaries dir> <trace dir> <data dir>

The binaries are `probe`, `native`, and `native-pgo` (the same program built
with a profile of these five projects). Needs the CSS and file lists that
trace.py writes. Takes turns, so that a slow moment hits all of them alike."""

import csv
import json
import subprocess
import sys
from pathlib import Path

import projects

ROUNDS = 4
PROBE_RUNS, NATIVE_RUNS = 25, 10
PARTS = ["check UTF-8", "find tokens", "look up and store", "write CSS", "total", "read files"]


def main():
    binaries, traces, data = map(Path, sys.argv[1:])
    building = subprocess.run(["pgrep", "-x", "rustc"], capture_output=True).stdout
    assert not building, "a build is running"
    counts = json.loads((data / "counts.json").read_text())
    low, high, probed = [], [], {}
    for turn in range(ROUNDS):
        for name, (entry, paths) in projects.load(traces).items():
            count = counts[name]
            distinct = sum(kind[1] for kind in count["expressions"].values())
            probe = subprocess.run(
                [binaries / "probe", str(PROBE_RUNS), traces / f"{name}.files",
                 traces / f"{name}.css", str(count["distinct user calls"]), str(distinct)],
                capture_output=True, check=True, text=True,
            )
            low += [[name, turn, *line.split(",")] for line in probe.stdout.split()]
            probed[name] = json.loads(probe.stderr)
            for same in ["files", "source bytes", "CSS bytes"]:
                assert probed[name][same] == count[same], f"{name}: other {same}"
            for build in ["native", "native-pgo"]:
                lines = subprocess.check_output(
                    [binaries / build, "time", str(NATIVE_RUNS), entry, *paths], text=True
                )
                high += [[name, build, turn, *line.split(",")] for line in lines.split()]
    building = subprocess.run(["pgrep", "-x", "rustc"], capture_output=True).stdout
    assert not building, "a build started while timing"
    with open(data / "low-samples.csv", "w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["project", "round", *(f"{p} ns" for p in PARTS), "instructions"])
        writer.writerows(low)
    with open(data / "high-samples.csv", "w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["project", "build", "round", "ns", "instructions"])
        writer.writerows(high)
    (data / "probe.json").write_text(json.dumps(probed, indent=1) + "\n")


if __name__ == "__main__":
    main()
