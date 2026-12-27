#!/bin/sh
# ROUTING: case-binary
set -u
cd workdir || exit
"$KIO_BIN" check nope
