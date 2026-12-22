"""Checks the dependency analysis by running units in another order.

    CORPUS_CACHE=... python3 reorder.py <native binary> <empty dir>

Each case edits a copy of an entry file so that its units run in a different
order. The CSS must hold the same rules, in whatever order. The units of the
first cases are independent. In the `@use` cases the analysis ties some of them
together, but only through a file that they share, which moves along, or through
a name that two private variables use. The controls move units that really need each other, or
change a value, and must not pass."""

import re
import subprocess
import sys
from collections import Counter
from pathlib import Path

import projects


def rules(css):
    """The rules of `css` as a bag: where each is nested, its selectors in any
    order (an `@extend` that runs earlier can list them in another order), and
    its declarations in order."""
    css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    parts = re.findall(r"\"(?:\\.|[^\"\\])*\"|'(?:\\.|[^'\\])*'|\((?:[^()]|\([^()]*\))*\)|[{};]|[^\"'{};()]+|.", css, flags=re.S)
    bag, context, text, body = Counter(), [], "", [[]]
    for part in parts:
        if part == "{":
            context.append(",".join(sorted(s.strip() for s in text.split(","))))
            body.append([])
            text = ""
        elif part in ";}":
            if text.strip():
                body[-1].append(text.strip())
            text = ""
            if part == "}":
                bag[tuple(context), tuple(body.pop())] += 1
                context.pop()
        else:
            text += part
    assert not context
    return bag


def move(text, first, second):
    """Swaps two lines that name `first` and `second`."""
    lines = text.split("\n")
    a, b = (next(i for i, l in enumerate(lines) if f'"{n}"' in l or f"'{n}'" in l) for n in (first, second))
    lines[a], lines[b] = lines[b], lines[a]
    return "\n".join(lines)


def reverse_after(text, name):
    """Reverses the order of every load that comes after the one of `name`."""
    lines = text.split("\n")
    start = next(i for i, l in enumerate(lines) if f'"{name}"' in l or f"'{name}'" in l) + 1
    loads = [i for i in range(start, len(lines)) if re.match(r"@(import|use|forward) ", lines[i])]
    for i, line in zip(loads, [lines[i] for i in reversed(loads)]):
        lines[i] = line
    return "\n".join(lines)


def main():
    native, work = sys.argv[1], Path(sys.argv[2])
    cache = projects.CACHE
    entries = projects.load(work)
    api = (cache / "bootstrap/scss/utilities/_api.scss").read_text()
    loop = "@each $breakpoint in map-keys($grid-breakpoints) {"
    backwards = api.replace(loop, "@each $breakpoint in (xxl, xl, lg, md, sm, xs) {", 1)
    assert backwards != api
    (work / "backwards").mkdir(parents=True, exist_ok=True)
    (work / "backwards/_api.scss").write_text(backwards)

    # name, project, file that lists the units, folder it loads from, edit, same rules?
    cases = [
        ("swap tables and buttons", "bootstrap", "scss/bootstrap.scss",
         lambda t: move(t, "tables", "buttons"), True),
        ("reverse everything after utilities", "bootstrap", "scss/bootstrap.scss",
         lambda t: reverse_after(t, "utilities"), True),
        ("reverse the breakpoints of utilities/api", "bootstrap", "scss/bootstrap.scss",
         lambda t: t.replace("utilities/api", "backwards/api"), True),
        ("@use: reverse everything after themes", "bulma", "sass/_index.scss",
         lambda t: reverse_after(t, "themes"), True),
        ("reverse everything after core", "font-awesome", "scss/fontawesome.scss",
         lambda t: reverse_after(t, "core"), True),
        ("@use: reverse the components", "uswds", "packages/uswds/_index.scss",
         lambda t: reverse_after(t, "uswds-typography"), True),
        ("control: maps before variables", "bootstrap", "scss/bootstrap.scss",
         lambda t: move(t, "variables", "maps"), False),
        ("control: utilities/api before utilities", "bootstrap", "scss/bootstrap.scss",
         lambda t: move(t, "utilities", "utilities/api"), False),
        ("control: another value for $spacer", "bootstrap", "scss/bootstrap.scss",
         lambda t: t.replace('@import "variables";', '$spacer: 2rem;\n@import "variables";'), False),
    ]
    failed = False
    for number, (name, project, listing, edit, same) in enumerate(cases):
        source = cache / project / listing
        entry, paths = entries[project]
        text = source.read_text()
        assert edit(text) != text, name
        outputs = []
        # Compile an unedited copy too, so that only the order differs.
        for variant, content in [("before", text), ("after", edit(text))]:
            copy = work / f"case{number}-{variant}.scss"
            copy.write_text(content)
            command = [native, "css", copy, source.parent, *paths, work]
            run = subprocess.run(command, capture_output=True, text=True)
            outputs.append(run.stdout if run.returncode == 0 else None)
        before, after = outputs
        assert before, f"{name}: the unedited copy failed"
        equal = after is not None and rules(before) == rules(after)
        ok = equal == same
        failed |= not ok
        result = "does not compile" if after is None else "same rules" if equal else "other rules"
        moved = "" if after is None else f", text {'same' if before == after else 'moved'}"
        print(f"{'ok  ' if ok else 'FAIL'} {project}: {name}: {result}{moved}, {sum(rules(before).values())} rules")
        if not ok and after:
            for rule, n in list((rules(before) - rules(after)).items())[:3]:
                print("   only before:", n, rule)
            for rule, n in list((rules(after) - rules(before)).items())[:3]:
                print("   only after: ", n, rule)
    sys.exit(failed)


if __name__ == "__main__":
    main()
