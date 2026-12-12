#!/bin/sh
# Compare digit strings at one opaque numeric type and truth values at Bool.
set -eu
cd workdir
"$KIO_BIN" test
