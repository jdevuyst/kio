#!/bin/sh
# SUBJECT: Go facade component names remain injective across module, type, member, underscore, and escape collisions.
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

out="$scratch/workdir/out/go"
stage="$scratch/driver"
mkdir -p "$stage/artifact" "$stage/.gocache" "$stage/.gotmp"
cp "$out"/*.go "$stage/artifact/"
cp "$scratch/host/main.go" "$stage/main.go"

cat >"$stage/go.mod" <<'EOF'
module driver

go 1.27
EOF

(
  cd "$stage"
  GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off \
    GOPROXY=off GOSUMDB=off \
    TEST_TELEMETRY_DIR="$stage/.telemetry" \
    GOCACHE="${GOCACHE:-$stage/.gocache}" GOTMPDIR="$stage/.gotmp" go run .
)
