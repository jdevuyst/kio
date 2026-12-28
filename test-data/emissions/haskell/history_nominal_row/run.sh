#!/bin/sh
# SUBJECT: A source row and a retained callback use their own Haskell types after a nominal becomes a row.
# CONTRACT: specs/backends/haskell.md, item naming and boundary views.
set -eu
scratch=$PWD
cp -R reintroduced "$scratch/next"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\npackage archive\n  ghc-options: -Werror=deprecations\n' > cabal.project
cabal v2-build --offline exe:nominal-row-history >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
grep -Fq 'type class retained for removed host declarations' "$scratch/build.log" || {
  printf 'the retired owner type class did not warn\n' >&2
  cat "$scratch/build.log" >&2
  exit 1
}
"$(cabal list-bin --offline exe:nominal-row-history)"
cp "$scratch/next/records.kio" src/records.kio
"$KIO_BIN" sig stage --force >&2
"$KIO_BIN" sig commit >&2
"$KIO_BIN" build "$KIO_TARGET"
cabal v2-build --offline exe:reintroduced-nominal >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:reintroduced-nominal)"
