#!/bin/sh
# ROUTING: case-binary
set -eu
cd workdir
"$KIO_BIN" check --no-cache
