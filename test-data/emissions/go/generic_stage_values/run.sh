#!/bin/sh
# SUBJECT: Checked generic stages retain native callbacks and opaque stored compounds through local, nested, interleaved, and partial applications.
# CONTRACT: specs/backends/go.md § FFI surface
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-case.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir -p "$scratch/gocache" "$scratch/gotmp" "$scratch/telemetry"
cd "$scratch/host"
if ! GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off \
  GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0 \
  GOCACHE="${GOCACHE:-$scratch/gocache}" GOTMPDIR="$scratch/gotmp" \
  TEST_TELEMETRY_DIR="$scratch/telemetry" go test -count=1 >"$scratch/test.log" 2>&1; then
  cat "$scratch/test.log" >&2
  exit 1
fi
printf 'ok\n'
