#!/bin/sh
set -u
cd workdir/src/nested || exit
"$KIO_BIN" fmt --check - < input.txt
