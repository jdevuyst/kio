#!/bin/sh
# SUBJECT: A sealed function using only a named row does not reserve an unused view module.
# CONTRACT: specs/backends/haskell.md, Item naming and Boundary views.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-named-row-owner.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
export CABAL_DIR="$scratch/cabal"
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R workdir "$scratch/current"
cp -R host "$scratch/host"
rm "$scratch/current/collision.sig.kio"

for state in current sealed; do
  (
    cd "$scratch/workdir"
    if [ "$state" = current ]; then
      cd "$scratch/current"
      "${KIO_BIN:?}" sig stage >/dev/null
      "${KIO_BIN:?}" sig commit >/dev/null
    fi
    "${KIO_BIN:?}" build "${KIO_TARGET:?}"
    printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
    cabal v2-build --offline exe:named-row-owner >"$scratch/build.log" 2>&1 || {
      cat "$scratch/build.log" >&2
      exit 1
    }
    "$(cabal list-bin --offline exe:named-row-owner)"
  )
done
