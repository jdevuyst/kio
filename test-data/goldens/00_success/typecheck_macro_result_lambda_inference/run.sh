#!/bin/sh
set -eu
cd workdir
"$KIO_BIN" test >/dev/null
