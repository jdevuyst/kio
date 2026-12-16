#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")

cp -R pkg.pkg.kio docs "$scratch/"
cd "$scratch" || exit

probe() {
  grep -E '^kiodoc-cache: (hit|miss) ' "$1" | sed -E 's/[0-9a-f]{64}/<key>/' | sort
}

KIO_DEBUG_DOC_CACHE=1 "$KIO_BIN" doc check >/dev/null 2>cold.err

KIO_DEBUG_DOC_CACHE=1 "$KIO_BIN" doc check >/dev/null 2>warm.err

perl -0pi -e 's/pub fn alpha\(\) -> T \{ "alpha" \}/pub fn alpha() -> T { "ALPHA" }/' docs/input.md
KIO_DEBUG_DOC_CACHE=1 "$KIO_BIN" doc check >/dev/null 2>edit.err

printf 'warm cache log:\n'
probe warm.err
printf 'edit cache log:\n'
probe edit.err
