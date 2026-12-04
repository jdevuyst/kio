#!/bin/sh
# A private fill compares the first components of two products. An imported
# type's byte offset in the caller happens to fall on its import declaration.
set -eu
cd workdir
capture=$(mktemp)
trap 'rm -f "$capture"' EXIT HUP INT TERM
status=0
"$KIO_BIN" check 2>"$capture" || status=$?
cat "$capture" >&2
if grep -Eq '^[[:space:]]*[0-9]+ \| import values ' "$capture"; then
  echo 'the expected result was attributed to the import declaration' >&2
  exit 1
fi
exit "$status"
