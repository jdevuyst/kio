#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
cp workdir/src/main.kio "$work/main.kio" || exit
cd "$work" || exit
"$KIO_BIN" fmt >/dev/null || exit
cat main.kio
"$KIO_BIN" fmt >/dev/null || exit
cat main.kio
