#!/bin/sh
# SUBJECT: Kio bottom crosses public host boundaries as Data.Void.Void.
# CONTRACT: specs/backends/haskell.md, bottom types.
set -eu
scratch=$PWD
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
rm -rf "$scratch/workdir/out"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:bottom-host-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:bottom-host-test)"
