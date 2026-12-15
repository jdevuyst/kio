#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" fmt --check . || exit
"$KIO_BIN" build "$KIO_TARGET" || exit
"$KIO_RUNNER" --protocol testapi-print out/"$KIO_TARGET"
