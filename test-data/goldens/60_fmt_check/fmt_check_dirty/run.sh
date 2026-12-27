#!/bin/sh
set -u
cd workdir || exit
out=$("$KIO_BIN" fmt --check src/main.kio)
status=$?
# Pin the dirty-path line on stdout (it's the case-relative path, and
# stable across implementations). The exit status is the load-bearing
# part — we forward it as the final exit so the runner's
# expected.exit assertion catches it.
printf '%s\n' "$out"
exit "$status"
