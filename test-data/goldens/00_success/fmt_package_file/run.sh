#!/bin/sh
set -u
if ! grep -Eq '^bridge[[:space:]]+\{[^}]+\}$' workdir/fmt_package_file.pkg.kio; then
  printf 'fixture must keep the bridge globs on one line\n' >&2
  exit 1
fi
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
cp workdir/fmt_package_file.pkg.kio "$work/fmt_package_file.pkg.kio" || exit
cd "$work" || exit
"$KIO_BIN" fmt >/dev/null || exit
cat fmt_package_file.pkg.kio
"$KIO_BIN" fmt >/dev/null || exit
cat fmt_package_file.pkg.kio
