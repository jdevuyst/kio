#!/bin/sh
# ROUTING: case-binary
# The imported match macro reports the uncovered nominal alternative.
set -u
cd workdir || exit
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" check
