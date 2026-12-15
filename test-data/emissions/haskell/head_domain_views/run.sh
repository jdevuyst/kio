#!/bin/sh
# SUBJECT: Live and retained callable product domains expose native flat views.
# CONTRACT: specs/backends/haskell.md, boundary views and patterns.
set -eu
scratch=$PWD
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:head-domain-views-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:head-domain-views-test)"
