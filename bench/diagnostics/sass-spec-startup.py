"""Time each real sass-spec launch through the CLI's first compiler call."""

import argparse
from contextlib import closing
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
root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root))
runner = import_module("run-sass-specs")
sys.path.insert(0, str(root / "ci"))
read_baseline = import_module("check-sass-spec").read_baseline


def timed_job(run_fixture, path, spec_dir, binary, *, baseline=frozenset()):
    intervals = []
    baseline_failures = 0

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
                if self.returncode:
                    raise RuntimeError(f"Exit {self.returncode} before startup marker: {stderr.strip()}")
                raise RuntimeError("Missing startup marker. Build with GRASS_BENCH_STARTUP=1")
            # The CLI returns 1 for a Sass error. A crash must never qualify
            # as an expected error, even for a case in the baseline.
            if self.returncode not in (0, 1):
                raise RuntimeError(f"Abnormal compiler exit {self.returncode}: {diagnostics.strip()}")
            ready = int(marker.split()[1])
            if not self.started <= ready <= time_ns():
                raise RuntimeError("Invalid compiler startup interval")
            intervals.append((self.started, ready))
            return stdout, diagnostics

    def timed_case(name, test, command):
        nonlocal baseline_failures
        before = len(intervals)
        result = runner.run_case(name, test, command, popen=TimedCompiler)
        _, passed, actual, _, _ = result
        if len(intervals) == before or (not passed and name not in baseline):
            raise RuntimeError(f"{name} failed: {actual[:500]}")
        if not passed:
            baseline_failures += 1
        return result

    results = run_fixture(path, spec_dir, binary, execute_case=timed_case)
    if len(intervals) != len(results):
        raise RuntimeError(f"{path} produced {len(intervals)} markers for {len(results)} cases")
    return baseline_failures, intervals


def covered_ns(intervals):
    """Wall time with at least one launch in progress, counting overlaps once."""
    total = 0
    end = 0
    for start, stop in sorted(intervals):
        total += max(0, stop - max(start, end))
        end = max(end, stop)
    return total


def measure(category, workers):
    baseline = read_baseline(root / "ci/sass-spec-baseline.txt")
    baseline_failures = 0
    intervals = []
    # Python time_ns and Rust SystemTime share the Unix epoch. Only the
    # parent uses its monotonic clock, to detect clock steps during the run.
    monotonic_start_ns = monotonic_ns()
    epoch_start_ns = time_ns()
    jobs = runner.completed_jobs(
        runner.SPEC_DIR, category, max_workers=workers,
        archive_job=partial(timed_job, runner.process_hrx, baseline=baseline),
        disk_job=partial(timed_job, runner.process_disk_test, baseline=baseline),
    )
    with closing(jobs):
        for _, job in jobs:
            failures, launches = job.result()
            baseline_failures += failures
            intervals.extend(launches)
    epoch_elapsed_ns = time_ns() - epoch_start_ns
    monotonic_elapsed_ns = monotonic_ns() - monotonic_start_ns
    if abs(epoch_elapsed_ns - monotonic_elapsed_ns) > 10_000_000:
        raise RuntimeError("System clock shifted during the benchmark")
    if not intervals:
        raise RuntimeError("No sass-spec cases found")

    launch_wall_ns = covered_ns(intervals)
    worker_ns = sum(stop - begin for begin, stop in intervals)
    return dict(
        cases=len(intervals),
        baseline_failures=baseline_failures,
        suite_seconds=monotonic_elapsed_ns / 1e9,
        launch_wall_seconds=launch_wall_ns / 1e9,
        launch_worker_seconds=worker_ns / 1e9,
        launch_wall_percent=100 * launch_wall_ns / monotonic_elapsed_ns,
        launch_capacity_percent=100 * worker_ns / (workers * monotonic_elapsed_ns),
    )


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
