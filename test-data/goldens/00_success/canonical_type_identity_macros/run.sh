#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" test >/dev/null || exit
"$KIO_BIN" check || exit
"$KIO_BIN" build kio-prime >/dev/null || exit
kio_prime="$(dirname "$KIO_BIN")/kio-prime"
cd out/kio-prime || exit
KIO_TEST_WARNING_INPUT=emitted-prime "$kio_prime" check
