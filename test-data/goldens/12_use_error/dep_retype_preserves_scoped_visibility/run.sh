#!/bin/sh
# ROUTING: case-binary
set -u
cd workdir || exit 1
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" check
