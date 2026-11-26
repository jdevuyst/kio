#!/bin/sh
# SUBJECT: A named existential payload keeps the direct rank-N projector and source row name.
# CONTRACT: specs/backends/haskell.md, Package API and Boundary views and patterns.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-existential-row.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:inspect-packed >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:inspect-packed)"
for nominal in Packed Choice; do
  cabal v2-exec --offline -- ghci -ignore-dot-ghci -v0 -package kio-packed >"$scratch/info" <<HS
import qualified Packed.Types.Modules.Api.$nominal as Value
:info Value.get
HS
  grep -F 'Packed.Modules.Api.Surface' "$scratch/info" >/dev/null || { cat "$scratch/info" >&2; exit 1; }
done
