#!/bin/sh
# SUBJECT: Written row aliases release unused contextual names while a genuinely different row retains its earlier name.
# CONTRACT: specs/backends/go.md § Stable boundary aliases.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-case.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir -p "$scratch/gotmp" "$scratch/telemetry"
cd "$scratch/host"
GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off \
  GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0 \
  GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry" go run .
