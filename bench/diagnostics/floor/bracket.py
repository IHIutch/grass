"""Builds the tables of README.md from the measurements in the data dir.

    python3 bracket.py <trace dir> <data dir>

Writes data/bracket.csv and prints the tables as Markdown."""

import csv
import json
import statistics
import sys
from pathlib import Path

from overlap import read_compiles
from projects import NAMES

TITLES = {
    "bootstrap": "Bootstrap", "tabler": "Tabler", "bulma": "Bulma",
    "uswds": "USWDS", "font-awesome": "Font Awesome",
}
# How much faster than Grass each part of a new engine is assumed to be:
# (loading, evaluation, everything after it). A judgement, not a measurement.
EXPECTED = (2, 2.5, 2)
CAUTIOUS = (1.3, 1.5, 1.3)
HOPEFUL = (4, 5, 4)


def rows(path):
    with open(path) as f:
        return list(csv.DictReader(f))


def spread(values):
    """The median, and the range that holds the middle 80%."""
    tenths = statistics.quantiles(values, n=10)
    return statistics.median(values), tenths[0], tenths[-1]


def table(header, lines):
    print("| " + " | ".join(header) + " |")
    print("|---|" + "---:|" * (len(header) - 1))
    for line in lines:
        print("| " + " | ".join(map(str, line)) + " |")
    print()


def main():
    traces, data = Path(sys.argv[1]), Path(sys.argv[2])
    counts = json.loads((data / "counts.json").read_text())
    for name, probed in json.loads((data / "probe.json").read_text()).items():
        counts[name]["tokens"] = probed["tokens"]
    low, high = rows(data / "low-samples.csv"), rows(data / "high-samples.csv")
    overlap = {
        (r["project"], r["units are"], r["function cache"], r["writers"]): r
        for r in rows(data / "overlap.csv")
    }
    bracket, low_side, sums, high_side = [], [], [], []
    for name in NAMES:
        mine = [r for r in low if r["project"] == name]
        column = lambda c: [int(r[f"{c} ns"]) / 1e6 for r in mine]
        total, start, end = spread(column("total"))
        read = statistics.median(column("read files"))
        low_side.append([
            TITLES[name],
            *(f"{statistics.median(column(c)):.3f}" for c in
              ["check UTF-8", "find tokens", "look up and store", "write CSS"]),
            f"**{total:.3f}** ({start:.3f}–{end:.3f})", f"{read:.2f}",
            f"{statistics.median(int(r['instructions']) for r in mine) / 1e6:.2f}",
        ])

        builds = {}
        for build in ["native", "native-pgo"]:
            samples = [r for r in high if (r["project"], r["build"]) == (name, build)]
            builds[build] = (
                *spread([int(r["ns"]) / 1e6 for r in samples]),
                statistics.median(int(r["instructions"]) for r in samples) / 1e6,
            )
        plain, pgo = builds["native"], builds["native-pgo"]
        high_side.append([
            TITLES[name],
            *(f"{b[0]:.2f} ({b[1]:.2f}–{b[2]:.2f})" for b in (plain, pgo)),
            f"{plain[3]:.0f}", f"{pgo[3]:.0f}",
        ])
        best = min(plain[0], pgo[0])

        phases = overlap[name, "import", "own", "every"]
        loading, evaluation = float(phases["loading ms"]), float(phases["evaluation ms"])
        after = plain[0] - loading - evaluation
        gain = float(phases["8 workers gain"])
        engine = lambda f: loading / f[0] + evaluation / f[1] + after / f[2]
        overlapped = lambda f: loading / f[0] + evaluation / f[1] / gain + after / f[2]
        bracket.append({
            "project": name,
            "low ms": f"{total:.3f}",
            "low with reading ms": f"{total + read:.3f}",
            "high ms": f"{best:.2f}",
            "high / low with reading": f"{best / (total + read):.0f}",
            "low as share of plain Grass": f"{total / plain[0]:.4f}",
            "plain Grass ms": f"{plain[0]:.2f}",
            "loading ms": f"{loading:.2f}",
            "evaluation ms": f"{evaluation:.2f}",
            "after evaluation ms": f"{after:.2f}",
            "gain with 8 workers": f"{gain:.2f}",
            "predicted engine ms": f"{engine(EXPECTED):.1f}",
            "hopeful engine ms": f"{engine(HOPEFUL):.1f}",
            "cautious engine ms": f"{engine(CAUTIOUS):.1f}",
            "predicted overlap ms": f"{overlapped(EXPECTED):.1f}",
            "hopeful overlap ms": f"{overlapped(HOPEFUL):.1f}",
            "cautious overlap ms": f"{overlapped(CAUTIOUS):.1f}",
        })

        measured = statistics.median(
            sum(s.own_time() for s in segments.values())
            for segments, _ in list(read_compiles(traces / f"time-{name}.tsv"))[5:]
        )
        whole = statistics.median(
            int(line.split()[2])
            for line in (traces / f"root-{name}.tsv").read_text().splitlines()[5:]
            if line.startswith("T")
        )
        sums.append([TITLES[name], f"{measured / 1e6:.2f}", f"{whole / 1e6:.2f}", f"{measured / whole - 1:+.1%}"])

    with open(data / "bracket.csv", "w", newline="") as f:
        writer = csv.DictWriter(f, bracket[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(bracket)

    ranged = lambda r, kind: f"{r[f'predicted {kind} ms']} ({r[f'hopeful {kind} ms']}–{r[f'cautious {kind} ms']})"
    table(
        ["Project", "Low side", "Low side, reading files", "High side", "Gap", "New engine, predicted", "With overlap, predicted"],
        [[TITLES[r["project"]], f"{float(r['low ms']):.2f}", f"{float(r['low with reading ms']):.2f}", r["high ms"],
          f"{r['high / low with reading']}×",
          ranged(r, "engine"), ranged(r, "overlap")] for r in bracket],
    )
    print("Low side, ms\n")
    table(["Project", "UTF-8", "Tokens", "Look up and store", "Write CSS", "Sum (middle 80%)", "Read files", "M instructions"], low_side)
    print("High side, ms\n")
    table(["Project", "Grass", "Grass with PGO", "M instructions", "with PGO"], high_side)
    print("Phases of plain Grass, ms\n")
    table(["Project", "Load files and parse", "Evaluate", "After evaluation"],
          [[TITLES[r["project"]], r["loading ms"], r["evaluation ms"], r["after evaluation ms"]] for r in bracket])
    print("Sum of segments against one timer around the whole evaluation, ms\n")
    table(["Project", "Segments", "Whole", "Difference"], sums)

    print("Counts\n")
    simple = [
        "files", "source bytes", "tokens", "user calls", "distinct user calls", "builtin calls",
        "includes", "declarations", "rules", "selectors", "distinct selectors",
        "extends", "extends matched", "CSS bytes",
    ]
    lines = [[key, *(f"{counts[n][key]:,}" for n in NAMES)] for key in simple]
    for place, key in enumerate(["expressions evaluated", "distinct expressions", "distinct, by place in the source"]):
        lines.append([key, *(f"{sum(k[place] for k in counts[n]['expressions'].values()):,}" for n in NAMES)])
    table(["", *TITLES.values()], lines)

    for how in ["import", "file", "statement"]:
        print(f"Overlap, units are: {how}\n")
        lines = []
        for name in NAMES:
            r = overlap[name, how, "own", "every"]
            lines.append([TITLES[name], r["units"], r["evaluation ms"], r["longest unit ms"], r["longest chain ms"],
                          *(f"{r[f'{w} workers gain']}×" for w in (2, 4, 8)),
                          f"{r['8 workers gain, 10 us a unit']}×" if how != "statement" else "–"])
        table(["Project", "Units", "Evaluate", "Longest unit", "Longest chain", "2 workers", "4", "8", "8, paying 10 µs a unit"], lines)
    print("Optimistic run, 8 workers, units are: import\n")
    lines = []
    for name in NAMES:
        r = overlap[name, "import", "own", "every"]
        lines.append([TITLES[name], f"{r['serial prefix ms']} of {r['evaluation ms']}", r["optimistic ms"],
                      r["best prefix ms"], f"{r['best prefix reruns']} of {r['units']}"])
    table(["Project", "Alone before the last needed write", "Then at once", "Best earlier start", "Units run again"], lines)


if __name__ == "__main__":
    main()
