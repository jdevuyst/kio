#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

pkgname=demo
tmpdir=$(mktemp -d "${TMPDIR:?}/tmpdir.XXXXXXXX") || fail "mktemp -d failed"

# `kio init` scaffolds <name>.pkg.kio + src/main.kio in cwd.
( cd "$tmpdir" && "$KIO_BIN" init "$pkgname" ) >/dev/null \
  || fail "kio init $pkgname: non-zero exit"

[ -f "$tmpdir/$pkgname.pkg.kio" ] \
  || fail "kio init: expected $pkgname.pkg.kio to be written"
[ -f "$tmpdir/src/main.kio" ] \
  || fail "kio init: expected src/main.kio to be written"

# The generated package must check clean under the current language.
( cd "$tmpdir" && "$KIO_BIN" check ) \
  || fail "kio check on a freshly-init'd package must exit 0"

# The generated source must already be in canonical form.
( cd "$tmpdir" && "$KIO_BIN" fmt --check ) \
  || fail "kio fmt --check on freshly-init'd source must exit 0"

printf 'kio init package checks clean\n'
