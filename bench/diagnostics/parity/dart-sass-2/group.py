"""Groups the cases of sass-spec for Dart Sass 2.3.0 that an engine for 1.109.0
fails, by the change in Dart Sass behind them.

usage: group.py OUTPUT_OF_COMPARE [CSV]

The input is what the engine's comparison tool prints for sass-spec at 281a59e7:
compare spec --root sass-spec/spec --entry "" --a all
"""
import collections
import csv
import re
import sys

# The first rule that fits counts: a name, what the path has to match, and what
# the text of the failure has to match.
RULES = [
    ("Error texts for invalid selectors", r"selector/|load_css/error|meta/load/error|issue_2779",
     r"\[OTHER ERROR\]"),
    ("Two selectors without a space, several or lone combinators", r"",
     r"Adjacent compound|valid on their own|invalid CSS|bogus-combinators|adjacent-compounds|expected selector"
     r"|only valid for nesting|doesn't have any properties|leading combinator"),
    ("@extend inside :is(), :where() and :has()", r"extend|selector/(replace|unify)", r""),
    ("@extend inside :is(), :where() and :has()", r"issue_2055", r""),
    ("Color functions removed (red(), lighten() ...)", r"issue_(151|1715)\b", r""),
    ("Color functions removed (red(), lighten() ...)", r"color/(obsolete|alpha)|global/color|obsolete\.hrx::color", r""),
    ("Color functions removed (red(), lighten() ...)", r"",
     r"no longer supported\. Suggestion|(lighten|darken|saturate|adjust-hue|red|green|blue|opacify)\("),
    ("Numbers without a unit in hsl() and hwb()", r"color/(hsl|hwb|adjust|change|scale)", r"unitless|to have unit \"%\" or no units"),
    ("Wrong units are errors now", r"", r"to have (an angle )?unit|to have no units|must have no units|function-units"),
    ("Wrong units are errors now", r"adjust/units|abs\.hrx::percentage", r""),
    ("sass:meta returns names without quotes", r"meta/(module_|calc_name|inspect|load/)", r'"'),
    ("+ and - with a space on one side only", r"operators|operations|precedence", r"could either be parsed"),
    ("+ and - with a space on one side only", r"", r"could either be parsed|strict-unary"),
    ("!global may not declare a new variable", r"", r"!global assignments may not"),
    ("!global may not declare a new variable", r"issue_1081\b", r""),
    ("meta.call() with a string, feature-exists()", r"issue_(1706|2472)\b", r""),
    ("One !default and one !global at most", r"", r"Only one !(default|global)"),
    ("No setting of private variables with `with`", r"", r"[Pp]rivate variable"),
    ("Arguments after a rest argument", r"", r"must come before rest"),
    ("meta.call() with a string, feature-exists()", r"", r"is not a function reference|call-string"),
    ("meta.call() with a string, feature-exists()", r"meta/call|obsolete|feature-test|issue_702|function_exists", r""),
    ("-x-expression(), -x-url() and names of functions", r"functions/special|function/name", r""),
    ("random() of CSS", r"random", r""),
    ("@elseif and @-moz-document", r"else|moz|document|issue_(1060|1648)\b", r""),
    ("/ makes a list", r"slash|/div", r""),
]


def group(path, text):
    for name, where, what in RULES:
        if re.search(where, path) and re.search(what, text):
            return name
    if " / " in text or "slash" in text.lower():
        return "/ makes a list"
    return "Others"


def main():
    text = open(sys.argv[1]).read()
    text = text[: re.search(r"^ +\d+ [A-Z][A-Z ]+$", text, re.M).start()]
    failures = [part for part in re.split(r"\n(?=\[)", text) if re.match(r"\[([A-Z ]+|refused)\]", part)]
    failures = [part for part in failures if not part.startswith("[LOST")]
    rows = []
    for part in failures:
        kind, name = re.match(r"\[([^]]+)\] (\S+?):? ", part + " ").groups()
        rows.append((group(name, part), kind, name.rstrip(":")))
    groups = collections.Counter(row[0] for row in rows)
    for name, count in groups.most_common():
        kinds = collections.Counter(row[1] for row in rows if row[0] == name)
        print(f"{count:5} {name}  ({', '.join(f'{n} {k.lower()}' for k, n in kinds.most_common())})")
    print(f"{len(rows):5} in all")
    if len(sys.argv) > 2:
        with open(sys.argv[2], "w", newline="") as file:
            writer = csv.writer(file, lineterminator="\n")
            writer.writerow(["change", "result", "case"])
            writer.writerows(sorted(rows))


main()
