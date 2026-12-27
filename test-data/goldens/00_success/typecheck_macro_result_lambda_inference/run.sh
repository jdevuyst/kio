#!/bin/sh
set -eu
cd workdir
"$KIO_BIN" test main.kio >/dev/null
