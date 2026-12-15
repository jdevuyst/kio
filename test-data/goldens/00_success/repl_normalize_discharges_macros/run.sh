#!/bin/sh
set -eu
cd workdir || exit
"$KIO_BIN" dep fetch >/dev/null || exit

mkdir -p out
rm -rf out/.kio-cache/equiv
KIO_DEBUG_EQUIV_CACHE=1 "$KIO_BIN" test >out/parity-cold.out 2>out/parity-cold.err
KIO_DEBUG_EQUIV_CACHE=1 "$KIO_BIN" test >out/parity-warm.out 2>out/parity-warm.err
cmp out/parity-cold.out out/parity-warm.out >/dev/null

for law in \
  pair_has_i32_matches_true \
  reordered_pair_has_i32_matches_true \
  reflected_unit_matches_constructor
do
  if ! grep -E "equiv-cache: hit [0-9a-f]{64} rne/main\.${law}$" \
    out/parity-warm.err >/dev/null
  then
    printf 'missing warm equiv-cache hit for rne/main.%s\n' "$law" >&2
    exit 1
  fi
done

cat out/parity-warm.out
printf ':normalize pair_has_i32()\n:normalize contains(((), 1[I32]))[I32]\n:normalize rep_of_unit()\n:normalize marker_fn()\n' | "$KIO_BIN" repl rne/main
