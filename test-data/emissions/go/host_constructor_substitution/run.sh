#!/bin/sh
# SUBJECT: Declaration-owned Go host carriers preserve concrete and generic compound payloads through Kio calls.
# CONTRACT: specs/backends/go.md, Host record contract and Structural and nominal types.
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
mkdir -p "$scratch/host/artifact" "$scratch/host/.gocache" "$scratch/host/.gotmp"
cp "$scratch/workdir/out/go/"*.go "$scratch/host/artifact/"
(
  cd "$scratch/host"
  GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off \
    GOCACHE="${GOCACHE:-$scratch/host/.gocache}" GOTMPDIR="$scratch/host/.gotmp" go run .
)
