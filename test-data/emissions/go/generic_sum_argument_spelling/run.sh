#!/bin/sh
# SUBJECT: Go documentation shows the written generic row and its actual native type arguments in sum constructors.
# CONTRACT: specs/backends/go.md § Structural and nominal types.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-sum-parameters.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd out/go
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
go doc -all . > "$scratch/public.txt"
python3 - "$scratch/public.txt" <<'PY'
from pathlib import Path
import re
import sys

documentation = Path(sys.argv[1]).read_text()

def check(constructor, expected):
    declaration = re.search(r"^func " + constructor + r"\[(\w+) [^,]+, (\w+) [^\]]+\]\(value (.+)\) \w+\[[^\]]+\]$", documentation, re.MULTILINE)
    assert declaration, constructor
    first, second, payload = declaration.groups()
    desired = expected.format(t=first, i=second)
    assert payload == desired, f"{constructor} takes {payload}; expected {desired}"

check("NewReplyPair", "Pair[{i}, {t}]")
check("NewNestedPair", "Pair[{i}, Product[{t}, {t}]]")
check("NewCapturedPair", "Pair[{i}, func() func({t}) func(Value) {t}]")
check("NewPhantomMarked", "Marked[Unit, {i}, {t}]")
check("NewPassResultPair", "Pair[{i}, Prepared[{t}]]")
print("ok")
PY
