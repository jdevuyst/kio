#!/bin/sh
# SUBJECT: Declaration-local patterns expose flat native structural views, including rank-N slots.
# CONTRACT: specs/backends/haskell.md, boundary views and patterns.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-views.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:declaration-views-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:declaration-views-test)"
if cabal v2-build --offline exe:declaration-views-bad-rank >"$scratch/bad-rank.log" 2>&1; then
  printf 'monomorphic callback accepted by rank-N view\n' >&2; exit 1
fi
grep -q 'Couldn.t match' "$scratch/bad-rank.log" || { cat "$scratch/bad-rank.log" >&2; exit 1; }
if cabal v2-build --offline exe:declaration-views-incomplete >"$scratch/incomplete.log" 2>&1; then
  printf 'incomplete sum match accepted\n' >&2; exit 1
fi
grep -q 'incomplete-patterns' "$scratch/incomplete.log" || { cat "$scratch/incomplete.log" >&2; exit 1; }
if cabal v2-build --offline exe:declaration-views-bad-correlation >"$scratch/bad-correlation.log" 2>&1; then
  printf 'mismatched correlated host type accepted\n' >&2; exit 1
fi
grep -q 'Couldn.t match' "$scratch/bad-correlation.log" || { cat "$scratch/bad-correlation.log" >&2; exit 1; }
