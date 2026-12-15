#!/bin/sh
# SUBJECT: Sealed signature history preserves the exact owner and view episodes.
# CONTRACT: specs/backends/haskell.md, item naming and boundary views.
set -eu
scratch=$PWD
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:history-member-owner-reintroduction >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:history-member-owner-reintroduction)"
