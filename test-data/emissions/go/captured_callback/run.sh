#!/bin/sh
# SUBJECT: A callback retains its original host when relayed through nested calls between instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

cd host
GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0 go run .
