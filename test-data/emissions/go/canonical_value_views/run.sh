#!/bin/sh
# SUBJECT: Native Go box arguments determine ordinary assignability. Typed views preserve role ownership and opaque access.
# CONTRACT: specs/backends/go.md, Abstract values and typed views.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-values.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
mkdir -p "$scratch/host/artifact" "$scratch/host/.gocache" "$scratch/host/.gotmp"
cp "$scratch/workdir/out/go/"*.go "$scratch/host/artifact/"
cd "$scratch/host"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off
export GOCACHE="${GOCACHE:-$scratch/host/.gocache}" GOTMPDIR="$scratch/host/.gotmp"
mkdir -p probes/control "$scratch/bin"
cp main.go probes/control/
for source in *.go.txt; do
  name=${source%.go.txt}
  mkdir "probes/$name"
  cp main.go "probes/$name/"
  cp "$source" "probes/$name/negative.go"
done

if go build -p=1 -json -o "$scratch/bin/" ./probes/... >"$scratch/build.jsonl"; then
  printf '%s\n' 'expected the invalid Go clients to fail compilation' >&2
  exit 1
fi
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) python=python ;; *) python=python3 ;; esac
"$python" - "$scratch/build.jsonl" <<'PYTHON'
import json
import re
import sys

diagnostics = {
    "wrong_index": "cannot use.*box",
    "distinct_native_boxes": r"cannot use box.*in argument to pkg\.Api\.UnboxCount",
    "private_payload": "unexported field body",
    "wrong_view_prepare": "cannot use.*in argument to .*Prepare",
    "wrong_view_recover": "cannot use prepared.*in argument to .*Unprepare",
}
failed = set()
output = {}
with open(sys.argv[1], encoding="utf-8") as events:
    for line in events:
        event = json.loads(line)
        package = event["ImportPath"]
        if event["Action"] == "build-fail":
            failed.add(package)
        elif event["Action"] == "build-output":
            output.setdefault(package, []).append(event["Output"])

for name, pattern in diagnostics.items():
    package = f"driver/probes/{name}"
    lines = "".join(output.get(package, [])).splitlines()
    if package not in failed:
        sys.exit(f"{name}.go.txt: expected a compile failure for {package}")
    if not any("negative.go:" in line and re.search(pattern, line) for line in lines):
        sys.exit(f"{name}.go.txt: expected {pattern!r}\n" + "\n".join(lines))
    failed.remove(package)
if failed:
    for package in sorted(failed):
        print("".join(output.get(package, [])), file=sys.stderr)
    sys.exit(f"unexpected failed packages: {', '.join(sorted(failed))}")
PYTHON
control=$scratch/bin/control
[ -f "$control" ] || control=$control.exe
"$control"
