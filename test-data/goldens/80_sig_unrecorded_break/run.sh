#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp workdir/*.kio "$scratch/"
cd "$scratch"
"$KIO_BIN" check >/dev/null
"$KIO_BIN" build js >/dev/null
"$KIO_BIN" sig status
