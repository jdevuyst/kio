#!/bin/sh
# ROUTING: case-binary
# The macro reports the first uncovered alternative even with a non-unit result.
set -u
cd workdir || exit
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" check
