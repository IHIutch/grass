"""Measure time inside Popen while running real sass-spec compiler jobs."""

import argparse
from concurrent.futures import ProcessPoolExecutor, as_completed
from importlib import import_module
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
from time import monotonic
from unittest.mock import patch

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
runner = import_module("run-sass-specs")


def timed_job(process, path):
    """Time only the launch, leaving communicate, timeouts and checks intact."""
    intervals = []
    popen = subprocess.Popen

    def launch(*args, **kwargs):
        start = monotonic()
        child = popen(*args, **kwargs)
        intervals.append((start, monotonic()))
        return child

    # One archive or disk job at a time per worker. The parent and the
    # independent CLI conformance run never see this temporary wrapper.
    with patch.object(subprocess, "Popen", launch):
        results = process(str(path), runner.SPEC_DIR, runner.GRASS)
    if len(intervals) != len(results):
        raise RuntimeError(f"Expected one launch per case in {path}")
    return results, intervals


def covered_seconds(intervals):
    """Wall time with at least one launch in progress, counting overlaps once."""
    total = 0.0
    end = float("-inf")
    for start, stop in sorted(intervals):
        total += max(0.0, stop - max(start, end))
        end = max(end, stop)
    return total


def measure(category, workers):
    # Match run_all's job order, process pool, and result transfers.
    start = monotonic()
    hrx, disk = runner.collect_work(runner.SPEC_DIR, category)
    results = []
    intervals = []
    with ProcessPoolExecutor(max_workers=workers) as pool:
        jobs = [pool.submit(timed_job, runner.process_hrx, path) for path in hrx]
        jobs.extend(pool.submit(timed_job, runner.process_disk_test, path) for path in disk)
        for job in as_completed(jobs):
            cases, launches = job.result()
            results.extend(cases)
            intervals.extend(launches)
    suite = monotonic() - start
    if not results or any(not passed for _, passed, *_ in results):
        raise RuntimeError("Require a passing suite before reporting startup")

    wall = covered_seconds(intervals)
    worker_seconds = sum(stop - begin for begin, stop in intervals)
    return dict(cases=len(results), suite_seconds=suite, launch_wall_seconds=wall,
                launch_worker_seconds=worker_seconds, launch_wall_percent=100 * wall / suite,
                launch_capacity_percent=100 * worker_seconds / (workers * suite))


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
