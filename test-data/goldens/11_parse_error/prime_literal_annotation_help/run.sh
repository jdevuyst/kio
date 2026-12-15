#!/bin/sh
set -eu
cd workdir
"$KIO_BIN" check
"$(dirname "$KIO_BIN")/kio-prime" check
