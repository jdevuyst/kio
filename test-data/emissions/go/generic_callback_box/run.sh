#!/bin/sh
# SUBJECT: A captured generic callback passes through an opaque host Box and remains callable from Go.
# CONTRACT: specs/backends/README.md § Generic substitution and opaque constructors
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir -p "$scratch/gotmp" "$scratch/telemetry"
cd "$scratch/host"
GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off \
  GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0 \
  GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry" go run .
