#!/bin/sh
# SUBJECT: Go semantic indices bind public generic construction, including recursive and opaque higher-kinded applications.
# CONTRACT: specs/backends/go.md, Package API and FFI surface.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-indices.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cp "$scratch/host/go.mod" "$scratch/workdir/"
cd "$scratch/workdir"
"${KIO_BIN:?}" test >/dev/null
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir -p "$scratch/gotmp"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off
export GOTMPDIR="$scratch/gotmp"
mkdir -p probes/control "$scratch/bin"
cp "$scratch/host/main.go" probes/control/
for source in "$scratch/host/"*.go.txt; do
  name=${source##*/}
  probe=probes/${name%.go.txt}
  mkdir "$probe"
  cp "$scratch/host/main.go" "$probe/"
  cp "$source" "$probe/negative.go"
done

# One admitted Go driver checks each independent client in turn.
if go build -p=1 -json -o "$scratch/bin/" ./probes/... >"$scratch/build.jsonl"; then
  printf '%s\n' 'expected the invalid Go clients to fail compilation' >&2
  exit 1
fi
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) python=python ;; *) python=python3 ;; esac
"$python" - "$scratch/host" "$scratch/build.jsonl" <<'PYTHON'
from collections import defaultdict
import json
from pathlib import Path
import re
import sys


host, build_log = map(Path, sys.argv[1:])
failures = set()
output = defaultdict(list)
with build_log.open(encoding="utf-8") as events:
    for line in events:
        event = json.loads(line)
        package = event["ImportPath"]
        if event["Action"] == "build-fail":
            failures.add(package)
        elif event["Action"] == "build-output":
            output[package].append(event["Output"])

diagnostics = {
    "wrong_kind": "does not satisfy.*KioIndexKind",
    "private_constructor": "Mk undefined",
    "private_projector": "Get undefined",
    "hidden_witness": "not enough type arguments|too many type arguments",
}
for source in sorted(host.glob("*.go.txt")):
    name = source.name.removesuffix(".go.txt")
    package = f"driver/probes/{name}"
    if package not in failures:
        sys.exit(f"{source.name}: expected a compile failure for {package}")
    failures.remove(package)
    pattern = diagnostics.get(name, "cannot use|does not match inferred type")
    if name.startswith("explicit_"):
        pattern = "cannot convert"
    lines = "".join(output[package]).splitlines()
    if not any("negative.go:" in line and re.search(pattern, line) for line in lines):
        sys.exit(f"{source.name}: expected {pattern!r}\n" + "\n".join(lines))

if failures:
    for package in sorted(failures):
        print("".join(output[package]), file=sys.stderr)
    sys.exit(f"unexpected failed packages: {', '.join(sorted(failures))}")
PYTHON
control=$scratch/bin/control
[ -f "$control" ] || control=$control.exe
"$control"
printf '%s\n' 'invalid semantic indices, kinds, conversions and private access rejected'
