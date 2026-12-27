#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
# Preserve the declared module suffix while formatting a scratch copy.
mkdir -p "$work/fmt_use" || exit
cp workdir/src/fmt_use/main.kio "$work/fmt_use/main.kio" || exit
cd "$work" || exit
"$KIO_BIN" fmt fmt_use/main.kio >/dev/null || exit
cat fmt_use/main.kio
"$KIO_BIN" fmt fmt_use/main.kio >/dev/null || exit
cat fmt_use/main.kio
