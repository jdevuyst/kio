#!/bin/sh
# SUBJECT: Polymorphic nominal heads retain their identity through public boundaries.
# CONTRACT: specs/backends/haskell.md, public nominal types.
set -eu
scratch=$PWD
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
rm -rf "$scratch/workdir/out"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:nominal-host-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:nominal-host-test)"
