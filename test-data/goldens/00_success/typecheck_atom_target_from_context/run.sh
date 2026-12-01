#!/bin/sh
# The expected result selects either component of the same product for ordinary and receiver-first calls.
set -u
cd workdir || exit
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" test >/dev/null
