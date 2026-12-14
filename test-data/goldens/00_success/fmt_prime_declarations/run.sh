#!/bin/sh
# Compare the formatted bytes of every module after each of two passes.
set -eu

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cp workdir/main.kio workdir/defs.kio workdir/data.kio "$work/"
for pass in 1 2; do
  (cd "$work" && "$KIO_BIN" fmt >/dev/null)
  for module in main defs data; do
    diff -u "expected/$module.kio.txt" "$work/$module.kio" || {
      printf 'formatting pass %s failed for %s.kio\n' "$pass" "$module" >&2
      exit 1
    }
  done
done
