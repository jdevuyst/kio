#!/bin/sh
# ROUTING: case-binary
# UFCS dispatch with an unbound callee fires the standard
# name-resolution diagnostic on the callee's path — exit 13.
set -u
cd workdir || exit
"$KIO_BIN" check
