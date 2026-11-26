#!/bin/sh
# SUBJECT: The public structural product family and source-owned nominal Product coexist.
# CONTRACT: specs/backends/haskell.md, Item naming, Declaration-local type names.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.structural-nominal-collision.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out"

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:structural-nominal-host-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:structural-nominal-host-test)"
