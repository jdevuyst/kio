#!/bin/sh
set -eu
cd workdir
capture=$(mktemp "${TMPDIR:?}/capture.XXXXXXXX")
status=0
"$KIO_BIN" check 2>"$capture" || status=$?
cat "$capture" >&2
if [ "$status" -ne 13 ]; then exit "$status"; fi
if grep -q 'suggestion: replace with' "$capture"; then
  echo 'unexpected automatic name replacement' >&2
  exit 1
fi
exit 13
