#!/bin/sh
# SUBJECT: Split and packed parameters preserve native types, callbacks, Unit and staged effects.
# CONTRACT: specs/backends/haskell.md, callable boundaries.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.source-parameters.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:grouping-host-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:grouping-host-test)"
