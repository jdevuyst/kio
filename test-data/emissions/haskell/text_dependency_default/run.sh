#!/bin/sh
# SUBJECT: A generated library named text can coexist with the standard text dependency.
# CONTRACT: specs/backends/haskell.md § Output layout
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cabal v2-build --offline readable-dependency >&2
binary=$(cabal list-bin --offline readable-dependency)
"$binary"
