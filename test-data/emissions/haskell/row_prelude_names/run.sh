#!/bin/sh
# SUBJECT: A source-owned row may have the name of a native sum or class.
# CONTRACT: specs/backends/haskell.md, boundary views and patterns.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-row-names.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:row-names-host >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:row-names-host)"
