"""Works out how much of an evaluation could overlap, from the traces that
patches/units.patch writes. See README.md for the definitions.

    python3 overlap.py <trace dir> <data dir>

Reads deps-<project>.tsv (one compile), time-<project>.tsv and
cold-<project>.tsv (many compiles each)."""

import csv
import heapq
import multiprocessing
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

from projects import NAMES

WORKERS = [2, 4, 8]
# Milliseconds: what starting a unit is assumed to cost, and how much work a
# worker should get for it.
HANDOFF, ENOUGH = 0.01, 0.1
OPTIMISTIC = [
    "8 workers gain, 10 us a unit",
    "serial prefix units", "serial prefix ms", "optimistic ms",
    "best prefix units", "best prefix ms", "best prefix reruns",
]


# What patches/units.patch counts for each segment, in its order. `extends` are
# the extensions that must match, one for each extender and target.
COUNTS = ["writes", "module changes", "effects", "extends", "root CSS nodes"]


class Segment:
    """One top-level statement of a file, or one iteration of a top-level loop."""

    def __init__(self, id, parent, kind, index, text, start, file):
        self.id, self.parent, self.kind, self.index = id, parent, kind, index
        self.text, self.start, self.file = text, start, file
        self.children, self.files = [], []
        self.end = None
        self.notes = []  # (order, "R" or "W", name)
        self.counts = None

    def own_count(self, which):
        """How many of one of COUNTS happened here and not in a child."""
        if which == "extends" and self.files:
            # Each module keeps its extends to itself, so a load sees none.
            return 0
        at = COUNTS.index(which)
        return self.counts[at] - sum(c.counts[at] for c in self.children)

    def own_time(self):
        return self.end - self.start - sum(c.end - c.start for c in self.children)


def read_compiles(path):
    """Yields {id: Segment} and the total nanoseconds for each compile."""
    segments, stack, files, order = {}, [], {}, 0
    for line in open(path):
        field = line.rstrip("\n").split("\t")
        what = field[0]
        order += 1
        if what == "S":
            parent = stack[-1] if stack else None
            segment = Segment(
                int(field[1]), parent, field[2], int(field[3]), field[4],
                int(field[5]), None,
            )
            segment.order = order
            if segment.kind == "iteration":
                segment.file = parent.file
            else:
                segment.file = files[parent.id if parent else 0]
            if parent:
                parent.children.append(segment)
            segments[segment.id] = segment
            stack.append(segment)
        elif what == "C":
            segment = stack.pop()
            assert segment.id == int(field[1])
            segment.end = int(field[2])
            segment.counts = [int(n) for n in field[3:]]
        elif what == "T":
            total = int(field[2])
        elif what == "F":
            files[int(field[1])] = field[3]
            if stack:
                stack[-1].files.append(field[3])
        elif what in "RW":
            segments[int(field[1])].notes.append((order, what, field[2]))
        elif what == "P":
            raise NotImplementedError("`@forward ... as` gives a name two spellings")
        elif what == "E":
            assert not stack
            yield segments, total
            segments, files = {}, {}
        else:
            raise ValueError(f"unexpected line: {line!r}")


def median_times(path):
    """{id: median own nanoseconds}, over every compile but the first five."""
    times = defaultdict(list)
    for number, (segments, _) in enumerate(read_compiles(path)):
        if number >= 5:
            for id, segment in segments.items():
                times[id].append(segment.own_time())
    return {id: statistics.median(values) for id, values in times.items()}


def short(file):
    """A file's path inside its project, or inside its folder for a generated entry."""
    return re.sub(r"^.*/(\.cache/[^/]+/(packages/)?|entries/[^/]+/)", "", file)


class Unit:
    def __init__(self, label):
        self.label, self.segments = label, []
        self.time = self.cold = 0


def inside(segment):
    yield segment
    for child in segment.children:
        yield from inside(child)


def group(segments, how):
    """Splits a compile into units that are contiguous in time.

    how = "import":    each import of the entry file, and each iteration of a
                       loop at the top level of the imported file. Everything
                       else that file loads belongs to it. An entry that only
                       hands over to one other file stands for that file.
    how = "file":      each file on its own, however deep, and each iteration
                       of a top-level loop in it.
    how = "statement": each top-level statement of each file."""
    units = []

    def add(key, label, segment):
        if not units or units[-1].key != key:
            units.append(Unit(label))
            units[-1].key = key
        units[-1].segments.append(segment)

    def label(segment):
        name = short(segment.file)
        return f"{name}[{segment.index}]" if segment.kind == "iteration" else name

    everything = sorted(segments.values(), key=lambda s: s.start)
    top = [s for s in everything if s.parent is None]
    if how == "import":
        while True:
            loads = [s for s in top if s.files]
            if len(loads) != 1 or len(loads[0].files) != 1:
                break
            before = [s for s in top if s is not loads[0]]
            for s in before:
                add("entry", label(s), s)
            add("entry", label(loads[0]), loads[0])
            top = loads[0].children
        for statement in top:
            if not statement.files:
                for s in inside(statement):
                    add(("own", statement.file, len(units) if s.kind == "iteration" else 0), label(s), s)
                continue
            # The time of the import itself, which is loading, not evaluation.
            name = short(statement.files[0])
            add((statement.id, 0), name, statement)
            part = 0
            for child in statement.children:
                if child.kind == "loop":
                    add((statement.id, part), name, child)
                    for iteration in child.children:
                        part += 1
                        for s in inside(iteration):
                            add((statement.id, part), f"{name}[{iteration.index}]", s)
                    part += 1
                else:
                    for s in inside(child):
                        add((statement.id, part), name, s)
    else:
        for s in everything:
            if how == "statement":
                add(s.id, f"{label(s)}:{s.index}", s)
            elif s.kind == "iteration":
                add(s.id, label(s), s)
            else:
                # A statement that is not a load keeps what it loads.
                owner = s
                while owner.parent and not owner.parent.files:
                    owner = owner.parent
                run = owner.file if owner.kind != "iteration" else owner.id
                add(run, label(owner), s)
    return units


def mixin_closure(segments):
    """{mixin name: every name its includes can lead to}, from the syntax."""
    includes = defaultdict(set)
    for segment in segments.values():
        current = None
        for word in segment.text.split():
            if word.startswith("+"):
                current = word[1:]
            elif current:
                includes[current].add(word)
    closure = {}
    for name in list(includes):
        reached, todo = set(), [name]
        while todo:
            for inner in includes.get(todo.pop(), ()):
                if inner not in reached:
                    reached.add(inner)
                    todo.append(inner)
        closure[name] = reached
    return closure


def dependencies(units, closure):
    """For each unit, the earlier units it needs.

    Two answers. `every`: all earlier writers of every name the unit reads.
    The trace has names only, so this holds even if two modules use one name.
    `last`: only the latest earlier writer, and only for names the unit read
    before writing them itself. This is exact if every name has one meaning.

    `shared` says which names tie two units together."""
    unit_of = {s.id: n for n, unit in enumerate(units) for s in unit.segments}
    shared = defaultdict(set)
    writers = defaultdict(list)
    every, last, reads_of = [], [], []
    for number, unit in enumerate(units):
        first_read, first_write = {}, {}
        for segment in unit.segments:
            for order, what, name in segment.notes:
                seen = first_read if what == "R" else first_write
                seen.setdefault(name, order)
                seen[name] = min(seen[name], order)
            # The trace names the mixins of a loop's body on the loop itself.
            text = segment.parent.text if segment.kind == "iteration" else segment.text
            if not any(word.startswith("+") for word in text.split()):
                for name in text.split():
                    for reached in {name} | closure.get(name, set()):
                        first_read.setdefault(reached, segment.order)
        # The loop works out what to iterate over, and hands it on in a local
        # variable that the trace does not see.
        loops = {
            unit_of[s.parent.id] for s in unit.segments if s.kind == "iteration"
        } - {number}
        needs_every, needs_last = set(loops), set(loops)
        for loop in loops:
            shared[number, loop].add("(loop)")
        for name, order in first_read.items():
            earlier = writers.get(name)
            if not earlier:
                continue
            needs_every.update(earlier)
            for writer in earlier:
                shared[number, writer].add(name)
            if name not in first_write or order < first_write[name]:
                needs_last.add(earlier[-1])
        every.append(needs_every)
        last.append(needs_last)
        reads_of.append(set(first_read))
        for name in first_write:
            writers[name].append(number)
    return every, last, reads_of, shared


def longest_chain(times, needs):
    finish, cause = [], []
    for time, needed in zip(times, needs):
        latest = max(needed, key=lambda n: finish[n], default=None)
        finish.append(time + (finish[latest] if latest is not None else 0))
        cause.append(latest)
    chain, at = [], max(range(len(times)), key=lambda n: finish[n])
    total = finish[at]
    while at is not None:
        chain.append(at)
        at = cause[at]
    return total, chain[::-1]


def schedule(times, needs, workers):
    """When `workers` finish, always starting the ready unit with the most
    work waiting behind it."""
    count = len(times)
    behind, users = list(times), [[] for _ in range(count)]
    for n in reversed(range(count)):
        for needed in needs[n]:
            users[needed].append(n)
            behind[needed] = max(behind[needed], times[needed] + behind[n])
    waiting = [len(n) for n in needs]
    ready = [(-behind[n], n) for n in range(count) if not waiting[n]]
    heapq.heapify(ready)
    running, now, free = [], 0, workers
    while ready or running:
        while ready and free:
            _, n = heapq.heappop(ready)
            heapq.heappush(running, (now + times[n], n))
            free -= 1
        now, done = heapq.heappop(running)
        free += 1
        for user in users[done]:
            waiting[user] -= 1
            if not waiting[user]:
                heapq.heappush(ready, (-behind[user], user))
    return now


def with_handoffs(units, times, needs, workers):
    """Like `schedule`, but starting a unit costs HANDOFF. Neighbouring
    iterations of one loop share a unit until it takes ENOUGH."""
    place, coarse, wanted, loop = [], [], [], None
    for unit, time, needed in zip(units, times, needs):
        name = unit.label.split("[")[0] if "[" in unit.label else None
        if name is None or name != loop or coarse[-1] >= ENOUGH:
            coarse.append(HANDOFF)
            wanted.append(set())
        loop = name
        place.append(len(coarse) - 1)
        coarse[-1] += time
        wanted[-1] |= {place[n] for n in needed} - {place[-1]}
    return schedule(coarse, wanted, workers)


def optimistic(times, needs, workers):
    """Runs a prefix alone, then everything else at once against the state the
    prefix left, then again whatever that got wrong, in dependency order.

    Returns the time and reruns if the prefix covers every write a later unit
    reads, and for the prefix that finishes first out of 100 tried."""
    count = len(times)
    barrier = max((n for needed in needs for n in needed), default=-1) + 1

    def run(prefix):
        wrong = [n for n in range(prefix, count) if any(d >= prefix for d in needs[n])]
        place = {n: i for i, n in enumerate(wrong)}
        # Anything that needs a unit that ran again has to run again as well;
        # `wrong` already has it, as that unit is past the prefix.
        first = schedule(times[prefix:], [()] * (count - prefix), workers)
        again = schedule(
            [times[n] for n in wrong],
            [{place[d] for d in needs[n] if d in place} for n in wrong],
            workers,
        )
        return sum(times[:prefix]) + first + again, len(wrong)

    safe = run(barrier)
    step = max(1, barrier // 100)
    best = min(
        ((*run(p), p) for p in [*range(0, barrier, step), barrier]), key=lambda r: (round(r[0], 2), r[1])
    )
    return barrier, safe, best


def analyze(project):
    traces = Path(sys.argv[1])
    summary, details, blockers, ties = [], [], [], []
    ((segments, _),) = read_compiles(traces / f"deps-{project}.tsv")
    warm = median_times(traces / f"time-{project}.tsv")
    cold = median_times(traces / f"cold-{project}.tsv")
    assert warm.keys() == segments.keys() == cold.keys()
    closure = mixin_closure(segments)
    loading = sum(warm[s.id] for s in segments.values() if s.files) / 1e6
    for how in ["import", "file", "statement"]:
        units = group(segments, how)
        assert sum(len(u.segments) for u in units) == len(segments)
        for unit in units:
            for s in unit.segments:
                # Finding, reading and parsing a file is not evaluation.
                if not s.files:
                    unit.time += warm[s.id] / 1e6
                    unit.cold += cold[s.id] / 1e6
        every, last, reads_of, shared = dependencies(units, closure)
        for clock in ["shared", "own"]:
            times = [u.time if clock == "shared" else u.cold for u in units]
            serial = sum(u.time for u in units)
            for rule, needs in [("every", every), ("last", last)]:
                chain, path = longest_chain(times, needs)
                row = {
                    "project": project, "units are": how,
                    "function cache": clock, "writers": rule,
                    "units": sum(any(not s.files for s in u.segments) for u in units),
                    "loading ms": f"{loading:.2f}",
                    "evaluation ms": f"{serial:.2f}",
                    "longest unit ms": f"{max(times):.2f}",
                    "longest chain ms": f"{chain:.2f}",
                }
                for workers in WORKERS:
                    took = schedule(times, needs, workers)
                    row[f"{workers} workers ms"] = f"{took:.2f}"
                    row[f"{workers} workers gain"] = f"{serial / took:.2f}"
                if how == "statement":
                    summary.append(row | dict.fromkeys(OPTIMISTIC, ""))
                    continue
                took = with_handoffs(units, times, needs, 8)
                row["8 workers gain, 10 us a unit"] = f"{serial / took:.2f}"
                # An iteration that starts early still gets its loop's list.
                by_name = [
                    {d for d in needed if shared[n, d] != {"(loop)"}}
                    for n, needed in enumerate(needs)
                ]
                barrier, safe, best = optimistic(times, by_name, 8)
                row |= {
                    "serial prefix units": barrier,
                    "serial prefix ms": f"{sum(times[:barrier]):.2f}",
                    "optimistic ms": f"{safe[0]:.2f}",
                    "best prefix units": best[2],
                    "best prefix ms": f"{best[0]:.2f}",
                    "best prefix reruns": best[1],
                }
                summary.append(row)
                if clock == "shared":
                    for n in path:
                        blockers.append([project, how, rule, units[n].label, f"{times[n]:.3f}"])
        if how == "import":
            users = [0] * len(units)
            for needed in every:
                for n in needed:
                    users[n] += 1
            for n, unit in enumerate(units):
                extends = sum(s.own_count("extends") for s in unit.segments)
                # Font Awesome has 2,000 iterations of a microsecond.
                if "[" in unit.label and unit.time < 0.01 and not extends:
                    continue
                for n_needed in sorted(every[n]):
                    names = sorted(shared[n, n_needed])
                    ties.append([
                        project, n, unit.label, n_needed, units[n_needed].label,
                        n_needed in last[n], len(names), " ".join(names[:8]),
                    ])
                names = {w[2] for s in unit.segments for w in s.notes if w[1] == "W"}
                details.append([
                    project, n, unit.label, f"{unit.time:.4f}", f"{unit.cold:.4f}",
                    len(reads_of[n]), len(names), len(every[n]), len(last[n]), users[n],
                    *(sum(s.own_count(c) for s in unit.segments) for c in COUNTS[1:]),
                ])
    return summary, details, blockers, ties


def main():
    data = Path(sys.argv[2])
    with multiprocessing.Pool(5) as pool:
        results = pool.map(analyze, NAMES)
    summary, details, blockers, ties = (sum(part, []) for part in zip(*results))
    data.mkdir(exist_ok=True)
    with open(data / "overlap.csv", "w", newline="") as f:
        writer = csv.DictWriter(f, summary[0].keys(), lineterminator="\n")
        writer.writeheader()
        writer.writerows(summary)
    with open(data / "units.csv", "w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow([
            "project", "unit", "label", "ms", "ms, own function cache",
            "names read", "names written", "needs (every)", "needs (last)", "needed by",
            *COUNTS[1:],
        ])
        writer.writerows(details)
    with open(data / "needs.csv", "w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow([
            "project", "unit", "label", "needs unit", "needed label", "also by last writer",
            "names", "first names",
        ])
        writer.writerows(ties)
    with open(data / "chains.csv", "w", newline="") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["project", "units are", "writers", "unit on the longest chain", "ms"])
        writer.writerows(blockers)


if __name__ == "__main__":
    main()
