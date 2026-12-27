#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp -R workdir/*.kio workdir/src "$scratch/"
cd "$scratch"
"$KIO_BIN" check
status=0
"$KIO_BIN" check --deny-warnings || status=$?
[ "$status" -eq 90 ]

"$KIO_BIN" build kio-prime >/dev/null
cmp app.sig.kio out/kio-prime/app.sig.kio
cd out/kio-prime
status=0
"$KIO_BIN" sig status >/dev/null || status=$?
[ "$status" -eq 80 ]
