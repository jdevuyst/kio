#!/bin/sh
# SUBJECT: Same-leaf host carriers keep distinct public names and storage across checked signature generations.
# CONTRACT: specs/backends/go.md § Item naming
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
cp wrong_carrier.go.txt wrong_carrier.go
if GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off \
  GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0 \
  GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry" \
  go build . >"$scratch/negative.log" 2>&1; then
  echo 'cross-declaration conversion unexpectedly compiled' >&2
  exit 1
fi
grep -F 'cannot convert value' "$scratch/negative.log" >/dev/null || {
  cat "$scratch/negative.log" >&2
  exit 1
}
