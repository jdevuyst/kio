#!/bin/sh
set -eu

format_root=$(mktemp -d "${TMPDIR:?}/format_root.XXXXXXXX")
mkdir -p "$format_root/api"
cp workdir/src/api/inner.kio "$format_root/api/inner.kio"
cd "$format_root"
"$KIO_BIN" fmt >/dev/null
cat api/inner.kio
"$KIO_BIN" fmt >/dev/null
cat api/inner.kio
