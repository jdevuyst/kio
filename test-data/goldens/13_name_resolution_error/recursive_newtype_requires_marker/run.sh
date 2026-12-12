#!/bin/sh
# ROUTING: case-binary
# A singleton nominal cycle must opt into its own head with `rec type`.
set -u
cd workdir || exit
"$KIO_BIN" check
