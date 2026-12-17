"""Summarize stderr from a compiler built with trace.patch."""

import re
import sys
from collections import defaultdict

groups = defaultdict(list)
for line in sys.stdin:
    match = re.fullmatch(r"(merge|set) (\d+) (\d+) (\d+) (true|false)\n", line)
    if match:
        op, size, owners, index, hit = match.groups()
        kind = "overwrite" if hit == "true" else "append"
        groups[f"{op}.{kind}"].append((int(size), int(owners), int(index)))
    elif match := re.fullmatch(r"append (\d+) (\d+)\n", line):
        groups["list.append"].append((*map(int, match.groups()), 0))

if not groups:
    sys.exit("No collection traces found")

print("operation,count,p50,p95,max,shared_entries,shared_index")
for op, rows in sorted(groups.items()):
    sizes = sorted(row[0] for row in rows)
    n = len(rows)
    shared = sum(owners > 1 for _, owners, _ in rows)
    indexed = sum(index > 1 for _, _, index in rows)
    print(op, n, sizes[n // 2], sizes[n * 95 // 100], sizes[-1], shared, indexed, sep=",")
