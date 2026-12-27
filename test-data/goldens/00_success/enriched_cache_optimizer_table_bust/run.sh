#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")

mkdir "$scratch/pkg"
cp -R workdir/. "$scratch/pkg/"
cd "$scratch/pkg" || exit

KIO_DEBUG_ENRICHED_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>cold.err

perl -0pi -e 's/pub fn wrap\(n: I32\) -> Wrap \{ Wrap\.mk\(n\) \}/pub fn wrap(n: I32) -> Wrap { let m = n; Wrap.mk(m) }/ == 1 or die "expected one wrap body edit\n"' src/a.kio
KIO_DEBUG_ENRICHED_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>body.err

cat >>src/a.kio <<'KIO'

pub type { Extra: . { pub mk; pub get; }; }
KIO
[ "$(grep -Fxc 'pub type { Extra: . { pub mk; pub get; }; }' src/a.kio)" -eq 1 ]
KIO_DEBUG_ENRICHED_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>nominal.err

printf 'cold cache log:\n'
grep -E '^enriched-cache: (hit|miss) ' cold.err | sed -E 's/[0-9a-f]{64}/<key>/' | sort
printf 'body-edit cache log:\n'
grep -E '^enriched-cache: (hit|miss) ' body.err | sed -E 's/[0-9a-f]{64}/<key>/' | sort
printf 'nominal-addition cache log:\n'
grep -E '^enriched-cache: (hit|miss) ' nominal.err | sed -E 's/[0-9a-f]{64}/<key>/' | sort
