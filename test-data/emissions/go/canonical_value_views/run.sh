#!/bin/sh
# SUBJECT: Native Go box arguments determine ordinary assignability. Typed views preserve role ownership and opaque access.
# CONTRACT: specs/backends/go.md, Abstract values and typed views.
set -eu

scratch=$PWD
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
"${KIO_CASE_TOOL:?}" inspect go-build-failures "$scratch/build.jsonl" negative.go: \
  driver/probes/wrong_index 'cannot use.*box' \
  driver/probes/distinct_native_boxes 'cannot use box.*in argument to pkg\.Api\.UnboxCount' \
  driver/probes/private_payload 'unexported field body' \
  driver/probes/wrong_view_prepare 'cannot use.*in argument to .*Prepare' \
  driver/probes/wrong_view_recover 'cannot use prepared.*in argument to .*Unprepare'
control=$scratch/bin/control
[ -f "$control" ] || control=$control.exe
"$control"
