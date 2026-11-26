#!/bin/sh
# SUBJECT: A legal source owner needs a shorter native Haskell filename.
# CONTRACT: specs/backends/haskell.md, item naming and module paths.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-long-owner.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:long-owner-filename-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:long-owner-filename-test)"
