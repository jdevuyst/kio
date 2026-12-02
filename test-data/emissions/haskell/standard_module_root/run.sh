#!/bin/sh
# SUBJECT: A generated module named Data.Kind coexists with the standard Data.Kind module.
# CONTRACT: specs/backends/haskell.md § Output layout
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-module-root.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cabal v2-build --offline standard-module-root >&2
binary=$(cabal list-bin --offline standard-module-root)
"$binary"
