#!/bin/sh
# SUBJECT: Public Haskell type synonyms retain source-written row names within opaque type arguments.
# CONTRACT: specs/backends/haskell.md, boundary views and patterns.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-declared-rows.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline lib:kio-address-book >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
for row in Contacts.Local Directory.Entry Contacts.nested; do
  cabal v2-exec --offline -- ghci -ignore-dot-ghci -v0 -package kio-address-book >"$scratch/info" <<EOF
:script ../host/contacts.ghci
:info $row
EOF
  tr -s '[:space:]' ' ' <"$scratch/info" >"$scratch/one-line"
  if ! grep -Fq 'Contacts.Contact h' "$scratch/one-line"; then
    cat "$scratch/info" >&2
    exit 1
  fi
done
printf 'nested same-owner and cross-owner row names ok\n'
