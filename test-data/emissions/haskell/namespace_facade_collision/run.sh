#!/bin/sh
# SUBJECT: Configured namespaces remain usable alongside standard and nominal names.
# CONTRACT: specs/backends/haskell.md, output layout and loading protocol.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.namespace-facade-collision.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out" "$scratch/workdir/nominal/out"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell nominal/out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:namespace-host-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:namespace-host-test)"
