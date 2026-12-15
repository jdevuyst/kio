#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" build kio-prime || exit
cd out/kio-prime || exit
KIO_TEST_WARNING_INPUT=emitted-prime "$KIO_BIN" build "$KIO_TARGET" || exit
"$KIO_RUNNER" --package-name exec_app_inj_prj_roundtrip_prime \
  --protocol testapi-print out/"$KIO_TARGET"
