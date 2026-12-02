#!/bin/sh
# SUBJECT: A package named main is importable through its default local module path.
# CONTRACT: specs/backends/go.md § Output layout
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.go-dependency.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
GOPROXY=off GOSUMDB=off GOWORK="$PWD/go.work" GOTOOLCHAIN=local go run .
