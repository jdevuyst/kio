#!/bin/sh
# ROUTING: case-binary
set -eu
cd workdir
exec "$KIO_BIN" check --no-cache
