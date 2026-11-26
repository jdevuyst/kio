#!/bin/sh
# SUBJECT: A source-owned callback stage has one runtime authoring type and exact static uses.
# CONTRACT: specs/backends/python.md § Readable type views
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-stage-aliases.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
pyright --project pyrightconfig.json consumer.py >&2
MYPYPATH=../workdir/out/python/src mypy --strict --python-version 3.10 \
  --no-incremental --cache-dir="$scratch/mypy-cache" consumer.py >&2
if pyright --project pyrightconfig.json --outputjson negative.py > negative.json; then
    printf '%s\n' 'The selected int callback accepted str.' >&2
    exit 1
fi
python3 - <<'PYTHON'
import json
from pathlib import Path
errors = [
    diagnostic for diagnostic in json.loads(Path("negative.json").read_text())["generalDiagnostics"]
    if diagnostic["severity"] == "error"
]
assert len(errors) == 1, errors
assert errors[0]["range"]["start"]["line"] == 5, errors
assert errors[0]["rule"] == "reportArgumentType", errors
PYTHON
PYTHONPATH=../workdir/out/python/src python3 consumer.py
