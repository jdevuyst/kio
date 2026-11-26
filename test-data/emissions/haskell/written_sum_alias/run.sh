#!/bin/sh
# SUBJECT: A written Haskell sum synonym is shared by provider and export without changing Either matching.
# CONTRACT: specs/backends/haskell.md, FFI surface and Item naming.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-sum.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:contacts-author >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:contacts-author)"
info() {
  cabal v2-exec --offline -- ghci -ignore-dot-ghci -v0 -package kio-contacts >"$scratch/info" 2>&1 <<INFO
:script ../host/public.ghci
:info $1
INFO
  tr -s '[:space:]' ' ' <"$scratch/info" >"$scratch/one-line"
}
contains() {
  if ! grep -Fq "$1" "$scratch/one-line"; then
    cat "$scratch/info" >&2
    exit 1
  fi
}
for public in Host.lookup Api.findContact; do
  info "$public"
  contains 'Records.LookupResult h ()'
done
info Records.LookupResult
contains 'Either (Shapes.Contact h)'
info Api.anonymous
contains 'Either'
if grep -Fq 'Records.LookupResult' "$scratch/one-line"; then
  cat "$scratch/info" >&2
  exit 1
fi
info Records.PrivateLookup
contains 'Not in scope:'
contains 'Records.PrivateLookup'
