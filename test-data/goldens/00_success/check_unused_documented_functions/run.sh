#!/bin/sh
set -eu
cd workdir
status=0
warnings=$("$KIO_BIN" check --deny-warnings 2>&1) || status=$?
printf '%s\n' "$warnings" >&2
test "$status" -eq 90
printf '%s\n' "$warnings" | awk '
  function file_line(location) { gsub(/\\/, "/", location); sub(/:[0-9]+:?$/, "", location); return location }
  /: warning\[unused-[a-z-]+\]: / { subject = file_line($1) }
  /^[[:space:]]*note:/ { print subject, file_line($NF) }
' | LC_ALL=C sort
