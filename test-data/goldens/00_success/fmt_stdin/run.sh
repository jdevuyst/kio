#!/bin/sh
set -u
input='mod x;fn id[A](x:A)->A{x}'
out=$(printf '%s' "$input" | "$KIO_BIN" fmt -)
status=$?
[ "$status" = 0 ] || { printf 'kio fmt - exited %s\n' "$status" >&2; exit 1; }
printf '%s\n' "$out"
# Idempotence: re-formatting the formatter's output should be a
# no-op (byte-identical, including the trailing newline the
# formatter always emits).
out2=$(printf '%s\n' "$out" | "$KIO_BIN" fmt -)
[ "$out" = "$out2" ] || { printf 'fmt - is not idempotent\n' >&2; exit 1; }
