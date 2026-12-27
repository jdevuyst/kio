#!/bin/sh
set -eu

cd workdir
export KIO_DEBUG_EQUIV_CACHE=1
export RAYON_NUM_THREADS=1
status=0
"$KIO_BIN" test a b >both.out 2>both.err || status=$?
test "$status" = 50
for module in a b; do
    status=0
    "$KIO_BIN" test "$module" >warm.out 2>warm.err || status=$?
    test "$status" = 50
    grep -q "^equiv-cache: hit .* ${module}[.]split" warm.err
    status=0
    "$KIO_BIN" test "$module" --no-cache >fresh.out 2>fresh.err || status=$?
    test "$status" = 50
    cmp fresh.out warm.out
done
"$KIO_BIN" test b
