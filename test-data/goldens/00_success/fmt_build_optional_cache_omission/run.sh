#!/bin/sh
set -u
if grep -Eq '(^|[;{}[:space:]])cache[[:space:]]' workdir/app.pkg.kio ||
   [ "$(grep -Ec '^  target (js|ts) \{.*\};?$' workdir/app.pkg.kio)" -ne 2 ]; then
  printf 'fixture must omit cache and keep both target blocks inline\n' >&2
  exit 1
fi
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
cp workdir/app.pkg.kio "$work/app.pkg.kio" || exit
cd "$work" || exit
"$KIO_BIN" fmt >/dev/null || exit
cat app.pkg.kio
"$KIO_BIN" fmt >/dev/null || exit
cat app.pkg.kio
