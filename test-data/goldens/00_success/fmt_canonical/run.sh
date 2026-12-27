#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
mkdir -p "$work/fmt_canonical" || exit
cp workdir/src/fmt_canonical/main.kio "$work/fmt_canonical/main.kio" || exit
cd "$work" || exit
"$KIO_BIN" fmt fmt_canonical/main.kio >/dev/null || exit
cat fmt_canonical/main.kio
"$KIO_BIN" fmt fmt_canonical/main.kio >/dev/null || exit
cat fmt_canonical/main.kio
