#!/bin/sh
set -eu
cd workdir
capture=$(mktemp "${TMPDIR:?}/capture.XXXXXXXX")
status=0
"$KIO_BIN" check 2>"$capture" || status=$?
cat "$capture" >&2
if grep -Eq '^[[:space:]]*[0-9]+ \| import values ' "$capture"; then
  echo 'the expected result was attributed to the import declaration' >&2
  exit 1
fi
exit "$status"
