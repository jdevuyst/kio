#!/bin/sh
# ROUTING: case-binary
# SUBJECT: A source word puts digits after its letters.
set -u
cd workdir || exit
"$KIO_BIN" check
