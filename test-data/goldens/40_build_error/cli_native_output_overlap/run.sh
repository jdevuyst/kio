#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp -R workdir "$scratch/app"
if [ -f IS_KIO_PRIME ]; then cp IS_KIO_PRIME "$scratch"; fi
cd "$scratch/app"
if [ ! -f ../IS_KIO_PRIME ]; then "$KIO_BIN" test >/dev/null; fi
"$KIO_BIN" check >/dev/null
mkdir out
printf 'keep\n' > out/Render
if [ ! -f out/render ]; then ln out/Render out/render; fi
status=0
"$KIO_BIN" build safe upper lower >"$scratch/stdout" 2>"$scratch/stderr" || status=$?
if [ -e out/other ]; then
    printf '%s\n' 'an independent target wrote before a known overlap was rejected' >&2
    exit 1
fi
if [ "$status" -ne 40 ] || ! grep -F 'conflicting output directories' "$scratch/stderr" >/dev/null; then
    cat "$scratch/stderr" >&2
    exit 1
fi
test "$(cat out/Render)" = keep
test "$(cat out/render)" = keep
cat "$scratch/stderr" >&2
exit "$status"
