#!/bin/sh
set -u
input='mod x;fn id[A](x:A)->A{x}'
out=$(printf '%s' "$input" | "$KIO_BIN" fmt --check -)
status=$?
# Pin the dirty marker line on stdout (`<stdin>`, stable across
# implementations). The exit status is the load-bearing part — we
# forward it as the final exit so the runner's expected.exit
# assertion catches it.
printf '%s\n' "$out"
exit "$status"
