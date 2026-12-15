#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" test || exit
"$KIO_BIN" test --include-deps
