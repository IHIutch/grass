"""Time each real sass-spec launch through the CLI's first compiler call."""

import argparse
from functools import partial
from importlib import import_module
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
from time import monotonic_ns, time_ns

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
runner = import_module("run-sass-specs")


def timed_job(process, path, spec_dir, binary):
    intervals = []

    class TimedCompiler(subprocess.Popen):
        def __init__(self, *args, **kwargs):
            self.started = time_ns()
            super().__init__(*args, **kwargs)

        def communicate(self, *args, **kwargs):
            # Preserve the runner's normal timeout and pipe draining. Only
            # the diagnostic binary prepends a timestamp to stderr.
            stdout, stderr = super().communicate(*args, **kwargs)
            marker, _, diagnostics = stderr.partition("\n")
            if not marker.startswith("grass-ready-ns "):
                raise RuntimeError("Build Grass with GRASS_BENCH_STARTUP=1")
            ready = int(marker.split()[1])
            if not self.started <= ready <= time_ns():
                raise RuntimeError("Invalid compiler startup interval")
            intervals.append((self.started, ready))
            return stdout, diagnostics

    results = process(path, spec_dir, binary, popen=TimedCompiler)
    if len(intervals) != len(results):
        raise RuntimeError(f"Missing startup marker in {path}. Build with GRASS_BENCH_STARTUP=1")
    return results, intervals


def covered_ns(intervals):
    """Wall time with at least one launch in progress, counting overlaps once."""
    total = 0
    end = 0
    for start, stop in sorted(intervals):
        total += max(0, stop - max(start, end))
        end = max(end, stop)
    return total


def measure(category, workers):
    results = []
    intervals = []
    # Python time_ns and Rust SystemTime share the Unix epoch. Only the
    # parent uses its monotonic clock, to detect clock steps during the run.
    start = monotonic_ns()
    epoch_start = time_ns()
    jobs = runner.completed_jobs(
        runner.SPEC_DIR, category, max_workers=workers,
        archive_job=partial(timed_job, runner.process_hrx),
        disk_job=partial(timed_job, runner.process_disk_test),
    )
    for _, job in jobs:
        cases, launches = job.result()
        results.extend(cases)
        intervals.extend(launches)
    elapsed = time_ns() - epoch_start
    suite = monotonic_ns() - start
    if abs(elapsed - suite) > 10_000_000:
        raise RuntimeError("System clock shifted during the benchmark")
    if not results or any(not passed for _, passed, *_ in results):
        raise RuntimeError("Require a passing suite before reporting startup")

    wall = covered_ns(intervals)
    worker_ns = sum(stop - begin for begin, stop in intervals)
    return dict(cases=len(results), suite_seconds=suite / 1e9, launch_wall_seconds=wall / 1e9,
                launch_worker_seconds=worker_ns / 1e9, launch_wall_percent=100 * wall / suite,
                launch_capacity_percent=100 * worker_ns / (workers * suite))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--category", help="e.g. callable (default: entire suite)")
    parser.add_argument("--runs", type=int, default=3)
    args = parser.parse_args()
    if args.runs < 1:
        parser.error("--runs must be positive")
    workers = os.cpu_count() or 4
    print(json.dumps(dict(binary=runner.GRASS, workers=workers, category=args.category)))
    samples = []
    for _ in range(args.runs):
        sample = measure(args.category, workers)
        print(json.dumps(sample), flush=True)
        samples.append(sample)
    if len({s["cases"] for s in samples}) != 1:
        raise RuntimeError("Inconsistent case counts")
    print(json.dumps({f"median_{key}": median(s[key] for s in samples)
                      for key in ("launch_wall_percent", "launch_capacity_percent")}))


if __name__ == "__main__":
    main()
