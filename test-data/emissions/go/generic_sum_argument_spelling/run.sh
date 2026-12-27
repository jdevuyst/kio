#!/bin/sh
# SUBJECT: Go documentation shows the written generic row and its actual native type arguments in sum constructors.
# CONTRACT: specs/backends/go.md § Structural and nominal types.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd out/go
export GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local GOWORK=off GOPROXY=off GOSUMDB=off GOTELEMETRY=off CGO_ENABLED=0
go doc -all . > "$scratch/public.txt"
"${KIO_CASE_TOOL:?}" inspect go-generic-sum-payloads "$scratch/public.txt"
