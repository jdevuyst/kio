#!/bin/sh
# SUBJECT: Go documentation names explicitly written product and sum types at each callable slot.
# CONTRACT: specs/backends/go.md § Stable boundary aliases.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd out/go
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
mkdir -p "$scratch/gotmp" "$scratch/telemetry"
export GOTMPDIR="$scratch/gotmp" TEST_TELEMETRY_DIR="$scratch/telemetry"
go doc -all . >"$scratch/doc"
"${KIO_CASE_TOOL:?}" inspect go-written-row-signatures "$scratch/doc"
