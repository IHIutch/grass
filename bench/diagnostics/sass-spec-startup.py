"""Estimate parallel CLI startup cost using the existing sass-spec case mix."""

import argparse
from collections import Counter
from concurrent.futures import ProcessPoolExecutor
from contextlib import redirect_stderr
from importlib import import_module
from io import StringIO
import json
import os
from pathlib import Path
from statistics import median
import subprocess
import sys
from time import perf_counter

sys.dont_write_bytecode = True
sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
runner = import_module("run-sass-specs")


def launch_group(count, binary):
    # One work item per archive or disk case, as in run_all. Subtract a
    # no-launch pass with the same pool and task sizes from the control.
    for _ in range(count):
        if binary:
            subprocess.run([binary, "--version"], capture_output=True, text=True,
                           check=True, timeout=5, start_new_session=True)


def control(groups, workers, binary):
    start = perf_counter()
    with ProcessPoolExecutor(max_workers=workers) as pool:
        jobs = [pool.submit(launch_group, n, binary) for n in groups]
        for job in jobs:
            job.result()
    return perf_counter() - start


def measure(category, workers, reverse):
    start = perf_counter()
    # run_all reports worker exceptions on stderr and omits those results.
    with redirect_stderr(StringIO()) as errors:
        results, _ = runner.run_all(runner.SPEC_DIR, category, max_workers=workers)
    suite = perf_counter() - start
    if errors.getvalue():
        raise RuntimeError(errors.getvalue())
    if not results or any(not passed for _, passed, *_ in results):
        raise RuntimeError("Require a passing suite before estimating startup")

    counts = Counter(name.split("::", 1)[0] for name, *_ in results)
    hrx, disk = runner.collect_work(runner.SPEC_DIR, category)
    groups = [counts.pop(str(path.relative_to(runner.SPEC_DIR)), 0) for path in hrx + disk]
    if counts:
        raise RuntimeError("Unmatched sass-spec jobs")
    order = ["empty", "version"]
    if reverse:
        order.reverse()
    times = {key: control(groups, workers, runner.GRASS if key == "version" else None)
             for key in order}
    return dict(cases=len(results), suite=suite, **times,
                startup_percent=100 * (times["version"] - times["empty"]) / suite)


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
    for i in range(args.runs):
        sample = measure(args.category, workers, i % 2)
        print(json.dumps(sample), flush=True)
        samples.append(sample)
    if len({s["cases"] for s in samples}) != 1:
        raise RuntimeError("Inconsistent case counts")
    print(json.dumps(dict(median_startup_percent=median(s["startup_percent"] for s in samples))))


if __name__ == "__main__":
    main()
