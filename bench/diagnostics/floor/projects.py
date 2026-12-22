"""The five projects this study measures, at the commits pinned in
bench/real-world/manifest.json."""

import json
import os
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[2]
CACHE = Path(os.environ.get("CORPUS_CACHE", REPO / "bench/real-world/.cache"))
NAMES = ["bootstrap", "tabler", "bulma", "uswds", "font-awesome"]


def load(work):
    """Returns {name: (entry, load paths)}. `work` gets USWDS's small entry file."""
    manifest = json.loads((REPO / "bench/real-world/manifest.json").read_text())
    pinned = {p["name"]: p for p in manifest["projects"]}
    projects = {}
    for name in NAMES:
        project, source = pinned[name], CACHE / name
        head = subprocess.check_output(
            ["git", "-C", source, "rev-parse", "HEAD"], text=True
        ).strip()
        assert head == project["commit"], f"{name} is at {head}"
        edited = subprocess.check_output(
            ["git", "--no-optional-locks", "-C", source, "status", "--porcelain", "-uno"]
        )
        assert not edited, f"{name} has local changes"
        entry = project["entry"]
        if entry.startswith("@prep/"):
            # In a folder of its own: next to a `uswds.css`, the entry's
            # `@forward "uswds"` would load that file.
            entry = Path(work) / "entries" / name / project["prep"]["file"]
            entry.parent.mkdir(parents=True, exist_ok=True)
            entry.write_text(project["prep"]["content"])
        else:
            entry = source / entry
        projects[name] = (str(entry), [str(source / p) for p in project["loadPaths"]])
    return projects
