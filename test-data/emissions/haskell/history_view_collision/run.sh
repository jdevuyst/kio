#!/bin/sh
# SUBJECT: A generated view retains its spelling after its older source competitor is removed.
# CONTRACT: specs/backends/haskell.md, item naming and boundary views.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-history-view.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:history-view-collision-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:history-view-collision-test)"
