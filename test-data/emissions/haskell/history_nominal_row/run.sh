#!/bin/sh
# SUBJECT: A source row and a retained callback use their own Haskell types after a nominal becomes a row.
# CONTRACT: specs/backends/haskell.md, item naming and boundary views.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-episode.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cp -R reintroduced "$scratch/next"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:nominal-row-history >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:nominal-row-history)"
cp "$scratch/next/records.kio" records.kio
"$KIO_BIN" sig stage --force >&2
"$KIO_BIN" sig commit >&2
"$KIO_BIN" build "$KIO_TARGET"
cabal v2-build --offline exe:reintroduced-nominal >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:reintroduced-nominal)"
