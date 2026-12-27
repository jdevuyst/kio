#!/bin/sh
set -eu

work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")
cp workdir/src/main.kio workdir/src/defs.kio workdir/src/data.kio "$work/"
for pass in 1 2; do
  (cd "$work" && "$KIO_BIN" fmt >/dev/null)
  for module in main defs data; do
    diff -u "expected/$module.kio.txt" "$work/$module.kio" || {
      printf 'formatting pass %s failed for %s.kio\n' "$pass" "$module" >&2
      exit 1
    }
  done
done
