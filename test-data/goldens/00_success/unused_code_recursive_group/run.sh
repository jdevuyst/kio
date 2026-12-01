#!/bin/sh
# A private helper reached through a second recursive group member is used.
set -eu
cd workdir
"$KIO_BIN" check --deny-warnings
