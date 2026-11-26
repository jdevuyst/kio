#!/bin/sh
# SUBJECT: Source-owned Haskell record patterns preserve field visibility and their native tuple type.
# CONTRACT: specs/backends/haskell.md, boundary views and patterns.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-named-rows.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:row-client >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:row-client)"
for client in forge reveal forge-secret; do
  if cabal v2-build --offline "exe:$client" >"$scratch/negative.log" 2>&1; then
    printf '%s unexpectedly passed\n' "$client" >&2
    exit 1
  fi
  grep -q 'Couldn.t match type' "$scratch/negative.log" || { cat "$scratch/negative.log" >&2; exit 1; }
done
if cabal v2-build --offline exe:duplicate-view >"$scratch/duplicate.log" 2>&1; then
  printf 'duplicate named row view unexpectedly exposed\n' >&2
  exit 1
fi
grep -Fq "Reply.Result'Field1" "$scratch/duplicate.log" || { cat "$scratch/duplicate.log" >&2; exit 1; }
