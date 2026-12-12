#!/bin/sh
# ROUTING: case-binary
# A standalone dot is native structure, not a fixed operator word.
set -u
cd workdir || exit
"$KIO_BIN" check
