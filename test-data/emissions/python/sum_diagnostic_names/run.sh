#!/bin/sh
# SUBJECT: Pyright describes the private alternatives of an authored sum with readable names.
# CONTRACT: specs/backends/python.md § Readable type views.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-sum-diagnostics.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
pyright --project pyrightconfig.json consumer.py > "$scratch/positive" || { cat "$scratch/positive" >&2; exit 1; }
PYTHONPATH=../workdir/out/python/src python3 consumer.py
if pyright --project pyrightconfig.json --outputjson diagnostic.py > "$scratch/result.json"; then exit 1; fi
python3 - "$scratch/result.json" <<'PY'
import json
from pathlib import Path
import sys

diagnostics = json.loads(Path(sys.argv[1]).read_text())["generalDiagnostics"]
assert len(diagnostics) == 2, diagnostics
info, error = diagnostics
assert info["severity"] == "information" and error.get("rule") == "reportArgumentType", diagnostics
assert all(Path(d["file"]).name == "diagnostic.py" for d in diagnostics), diagnostics
for d in diagnostics:
    message = d["message"]
    assert "OutcomeLeft" in message and "OutcomeRight" in message, message
    assert "KioShape_" not in message, message
PY
printf 'readable sum diagnostics\n'
