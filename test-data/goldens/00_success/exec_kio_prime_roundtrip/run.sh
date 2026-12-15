#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" build kio-prime || exit
cd out/kio-prime || exit
KIO_TEST_WARNING_INPUT=emitted-prime "$KIO_BIN" build "$KIO_TARGET" || exit
"$KIO_RUNNER" --package-name exec_kio_prime_roundtrip \
  --protocol testapi-print-macro-bool-string out/"$KIO_TARGET"
