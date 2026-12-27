#!/bin/sh
set -eu
cd workdir
"$KIO_BIN" check main.kio
"$(dirname "$KIO_BIN")/kio-prime" check main.kio
