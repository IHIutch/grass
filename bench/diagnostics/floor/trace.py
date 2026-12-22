"""Collects what steps 1 and 2 need. Stops if an instrumented build changes the
CSS of any project.

    CORPUS_CACHE=... python3 trace.py <binaries dir> <trace dir> <data dir>

The binaries are builds of `native`: `native` itself, `counts` with
patches/counts.patch and `units` with patches/units.patch."""

import json
import os
import re
import subprocess
import sys
from pathlib import Path

import projects
from reorder import rules

RUNS = "30"


def main():
    binaries, traces, data = map(Path, sys.argv[1:])
    traces.mkdir(parents=True, exist_ok=True)
    counts = {}
    for name, (entry, paths) in projects.load(traces).items():
        plain = subprocess.check_output([binaries / "native", "css", entry, *paths])
        files = subprocess.check_output([binaries / "native", "files", entry, *paths])
        (traces / f"{name}.css").write_bytes(plain)
        (traces / f"{name}.files").write_bytes(files)

        def traced(binary, mode, arguments, out):
            path = traces / f"{out}-{name}.tsv"
            path.unlink(missing_ok=True)
            environment = os.environ | {"FLOOR_UNITS": mode, "FLOOR_OUT": str(path)}
            return subprocess.run(
                [binaries / binary, *arguments, entry, *paths],
                capture_output=True, check=True, env=environment,
            )

        run = traced("counts", "", ["css"], "none")
        assert run.stdout == plain, f"counting changed the CSS of {name}"
        counts[name] = json.loads(run.stderr.decode().splitlines()[-1]) | css_counts(plain.decode())
        assert counts[name]["files"] == len(files.splitlines())
        # Emptying a loop's scope between iterations must not matter either.
        for mode, out in [("deps", "deps"), ("time,isolate", "isolated"), ("time,cold", "cold")]:
            run = traced("units", mode, ["css"], out)
            assert run.stdout == plain, f"tracing with {mode} changed the CSS of {name}"
        for mode in ["time", "root", "cold"]:
            flags = "time,cold" if mode == "cold" else mode
            traced("units", flags, ["time", RUNS], mode)
        print(f"{name}: same CSS from every build")
    data.mkdir(exist_ok=True)
    (data / "counts.json").write_text(json.dumps(counts, indent=1) + "\n")


def css_counts(css):
    """What the CSS holds. A rule inside `@media` counts where it stands."""
    bag = rules(css)
    selectors, distinct, count = 0, set(), 0
    for (context, body), times in bag.items():
        inner = context[-1]
        keyframe = any(re.match(r"@(-\w+-)?keyframes", c) for c in context[:-1])
        if not inner.startswith("@") and not keyframe:
            names = [s for s in split_selectors(inner)]
            selectors += len(names) * times
            distinct.update(names)
        count += times
    return {
        "declarations": sum(len(body) * times for (_, body), times in bag.items()),
        "rules": count,
        "selectors": selectors,
        "distinct selectors": len(distinct),
        "CSS bytes": len(css.encode()),
    }


def split_selectors(text):
    """Splits at the commas that are not inside `:is(...)` and the like."""
    depth, start = 0, 0
    for at, char in enumerate(text):
        depth += (char == "(") - (char == ")")
        if char == "," and depth == 0:
            yield text[start:at]
            start = at + 1
    yield text[start:]


if __name__ == "__main__":
    main()
