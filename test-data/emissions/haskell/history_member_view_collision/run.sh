#!/bin/sh
# SUBJECT: A public nominal-member view keeps its history-selected module and private members stay hidden.
# CONTRACT: specs/backends/haskell.md, item naming and boundary views.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-history-member.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:history-member-view-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:history-member-view-test)"
if cabal v2-build --offline exe:history-member-private-test >"$scratch/private.log" 2>&1; then
  printf 'private nominal projector is visible\n' >&2; exit 1
fi
grep -q 'Not in scope' "$scratch/private.log" || { cat "$scratch/private.log" >&2; exit 1; }
