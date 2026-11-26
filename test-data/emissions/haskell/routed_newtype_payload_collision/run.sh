#!/bin/sh
# SUBJECT: A qualified public newtype resolves to its exact declaring owner.
# CONTRACT: specs/backends/haskell.md, public nominal types.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.routed-newtype.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:routed-host-test >"$scratch/host.log" 2>&1 || { cat "$scratch/host.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:routed-host-test)"
if cabal v2-build --offline exe:wrong-host-test >"$scratch/wrong.log" 2>&1; then
  printf 'routed_newtype: wrong owner unexpectedly accepted\n' >&2
  exit 1
fi
if ! grep -Fq "Couldn't match" "$scratch/wrong.log"; then
  printf 'routed_newtype: negative fixture failed for an unrelated reason\n' >&2
  cat "$scratch/wrong.log" >&2
  exit 1
fi
