#!/bin/sh
# SUBJECT: Eliminating a bottom value preserves the host call and leaves no unreachable statements for go vet.
# CONTRACT: specs/backends/go.md
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
mkdir -p "$scratch/gocache" "$scratch/gotmp" "$scratch/telemetry"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off
export GOTELEMETRY=off CGO_ENABLED=0 GOCACHE="${GOCACHE:-$scratch/gocache}"
export GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry"
go vet terminal
if ! go test -count=1 >"$scratch/test.log" 2>&1; then
  cat "$scratch/test.log" >&2
  exit 1
fi
printf 'ok\n'
