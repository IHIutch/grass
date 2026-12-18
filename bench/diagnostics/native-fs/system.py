"""Cross-check the profile's native API attempts with Darwin task counters."""
import csv
import subprocess
import sys
from collections import Counter, defaultdict
from pathlib import Path
from statistics import median

OPERATIONS = ("read", "read_dir", "realpath", "is_file", "is_dir", "symlink_metadata")


def measure(work, name, args):
    with (work / f"{name}-paths.csv").open(newline="") as file:
        expected = Counter({
            (op, row["path"]): int(row[op])
            for row in csv.DictReader(file) for op in OPERATIONS if int(row.get(op, 0))
        })
    args = [*args, "--style=expanded", "--no-source-map"]
    plain = subprocess.run([work / "plain", *args], capture_output=True, check=True)
    samples = defaultdict(list)
    with (work / f"{name}-system.csv").open("w", newline="") as file:
        writer = csv.writer(file, lineterminator="\n")
        writer.writerow(["run", "operation", "path", "unix_calls", "system_ns"])
        for run in range(-1, 16):
            result = subprocess.run([work / "system", *args], capture_output=True, check=True)
            diagnostics = bytearray()
            seen = Counter()
            calls = Counter()
            nanos = Counter()
            for line in result.stderr.splitlines(keepends=True):
                if not line.startswith(b"fs-system\t"):
                    diagnostics.extend(line)
                    continue
                _, op, count, elapsed, path = line.decode().removesuffix("\n").split("\t", 4)
                seen[op, path] += 1
                calls[op] += int(count)
                nanos[op] += int(elapsed)
                if run > 0:
                    writer.writerow([run, op, path, count, elapsed])
            if seen != expected or not seen:
                raise ValueError(f"{name} native operation paths changed")
            if result.stdout != plain.stdout or diagnostics != plain.stderr:
                raise ValueError(f"{name} CSS or diagnostics changed")
            if run > 0:
                for op in calls:
                    samples[op].append((calls[op], nanos[op]))
                samples["total"].append((calls.total(), nanos.total()))

    print(name, "operation, min/median/max Unix calls, median system ms")
    for op, values in samples.items():
        counts, times = zip(*values)
        print(op, min(counts), median(counts), max(counts), round(median(times) / 1e6, 3))


if __name__ == "__main__":
    work = Path(sys.argv[1]).resolve()
    fixtures = Path("bench/fixtures/fetched").resolve()
    measure(work, "uswds", [work / "entry/input.scss", "-I", fixtures / "uswds/packages"])
    scss = fixtures / "bootstrap/scss"
    measure(work, "bootstrap", [scss / "bootstrap.scss", "-I", scss])
