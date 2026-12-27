#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")

mkdir "$scratch/pkg"
cp -R workdir/. "$scratch/pkg/"
cd "$scratch/pkg" || exit

KIO_DEBUG_ENRICHED_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>cold.err

perl -0pi -e 's/pub fn fb\(\) \{ \(\) \}/pub fn fb() { let _ = (); () }/' src/b.kio
KIO_DEBUG_ENRICHED_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>edit.err

printf 'cold cache log:\n'
grep -E '^enriched-cache: (hit|miss) ' cold.err | sed -E 's/[0-9a-f]{64}/<key>/' | sort
printf 'edit cache log:\n'
grep -E '^enriched-cache: (hit|miss) ' edit.err | sed -E 's/[0-9a-f]{64}/<key>/' | sort
