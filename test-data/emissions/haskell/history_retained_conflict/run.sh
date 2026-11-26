#!/bin/sh
# SUBJECT: Retained host compatibility controls actual public module claims.
# CONTRACT: specs/backends/haskell.md, retained host items and item naming.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-retained-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:history-retained-conflict >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:history-retained-conflict)"
if cabal v2-build --offline exe:history-retained-conflict-absent >"$scratch/absent.log" 2>&1; then
  printf 'incompatible retained host unexpectedly exposed\n' >&2; exit 1
fi
grep -Fq 'Collision.Host.Api' "$scratch/absent.log" || { cat "$scratch/absent.log" >&2; exit 1; }
