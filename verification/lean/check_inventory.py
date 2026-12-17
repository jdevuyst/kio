"""Reconcile Lean sources and axiom lists with this run's fresh build."""

import os
import sys
from pathlib import Path


def fail(error):
    raise error


def check_inventory(suite, build):
    objects = build / ".lake/build/lib/lean"
    checked = set((build / "checked").read_text().splitlines())
    skipped = []
    for directory, children, files in os.walk(suite, onerror=fail):
        children[:] = [name for name in children if not name.startswith(".")]
        for name in files:
            if not name.endswith((".lean", "axioms.expected")):
                continue
            source = (Path(directory) / name).relative_to(suite)
            if source.as_posix() in checked:
                continue
            if source.suffix == ".lean" and (objects / source.with_suffix(".olean")).is_file():
                continue
            skipped.append(source.as_posix())
    if skipped:
        raise SystemExit("Lean inputs not checked by the proof suite:\n" + "\n".join(sorted(skipped)))


if __name__ == "__main__":
    check_inventory(Path(__file__).resolve().parent, Path(sys.argv[1]))
