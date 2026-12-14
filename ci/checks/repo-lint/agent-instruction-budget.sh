#!/bin/sh
# Check the repository's share of the instruction budget on each discovery path.
set -eu
cd "$(git -C "$(dirname "$0")" rev-parse --show-toplevel)"
# shellcheck disable=SC1091
. "ci/infra/python.sh"
"$CI_PYTHON" - <<'PY'
import os
from pathlib import Path
import subprocess
import sys

# Leave 8 KiB of the 32 KiB default for global instructions and framing.
limit = 24 * 1024
names = ("AGENTS.md", "AGENTS.override.md")
entries = subprocess.check_output(["git", "ls-files", "-z", "--cached", "--others",
                                   "--exclude-standard", "--", *names,
                                   ":(glob)**/AGENTS.md", ":(glob)**/AGENTS.override.md"])
directories = {}
for entry in entries.split(b"\0"):
    if entry:
        path = Path(os.fsdecode(entry))
        if path.is_file():
            directories.setdefault(path.parent, []).append(path)

# A directory supplies at most one file. Budget for its larger spelling so the
# ordinary file will still fit if a higher-priority override is removed.
sizes = {directory: max(file.stat().st_size for file in files)
         for directory, files in directories.items()}
largest = 0
failed = False
for directory in sorted(directories):
    parts = [sizes[parent] for parent in (directory, *directory.parents)
             if sizes.get(parent)]
    total = sum(parts) + 2 * max(0, len(parts) - 1)
    largest = max(largest, total)
    if total > limit:
        print(f"{directory}: instruction chain uses {total} bytes (limit {limit})",
              file=sys.stderr)
        failed = True
if failed:
    sys.exit(1)
print(f"Largest repository instruction chain: {largest} bytes (limit {limit})")
PY
