#!/bin/sh
# SUBJECT: Haskell exposes bridged modules without exposing unbridged modules.
# CONTRACT: specs/backends/haskell.md, package facade and visibility.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.unbridged-public-surface.XXXXXX")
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
cabal v2-build --offline exe:visible-host >"$scratch/visible.log" 2>&1
"$(cabal list-bin --offline exe:visible-host)"
if cabal v2-build --offline exe:hidden-host >"$scratch/hidden.log" 2>&1; then
  printf 'unbridged_public_surface: unbridged module unexpectedly compiled\n' >&2
  exit 1
fi
if ! grep -Fq 'UnbridgedPublicSurface.Modules.Hidden' "$scratch/hidden.log"; then
  printf 'unbridged_public_surface: hidden-host fixture failed for an unrelated reason\n' >&2
  cat "$scratch/hidden.log" >&2
  exit 1
fi
