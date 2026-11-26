#!/bin/sh
# SUBJECT: A new same-leaf opaque nominal leaves the original native name owned by the sealed declaration.
# CONTRACT: specs/backends/go.md § Item naming
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-case.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

mkdir -p "$scratch/gotmp" "$scratch/telemetry"
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off
export GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
export GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry"
cd "$scratch/host"
go run .
cp wrong_type.go.txt wrong_type.go
if go build . >"$scratch/wrong-type.log" 2>&1; then
  echo "opaque carriers for different declarations were interchangeable" >&2
  exit 1
fi
grep -q 'cannot use .*Ticket_.* as .*Ticket' "$scratch/wrong-type.log"
