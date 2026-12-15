#!/bin/sh
# ROUTING: case-binary
set -eu
work=$(mktemp -d "${TMPDIR:-/tmp}/kio-fmt-utf8.XXXXXX")
cp workdir/main.kio "$work/input"
printf '// \377\n' >>"$work/input"
cp "$work/input" "$work/broken.kio"

for mode in file stdin check-file check-stdin; do
    case "$mode" in
        file) set -- "$work/broken.kio" ;;
        stdin) set -- - ;;
        check-file) set -- --check "$work/broken.kio" ;;
        check-stdin) set -- --check - ;;
    esac
    status=0
    "$KIO_BIN" fmt "$@" <"$work/input" >"$work/stdout" 2>"$work/stderr" || status=$?
    cat "$work/stderr" >&2
    test "$status" -eq 11
    test ! -s "$work/stdout"
    cmp "$work/input" "$work/broken.kio"
    grep -qF 'error[parse-error]' "$work/stderr"
    grep -qF 'UTF-8' "$work/stderr"
done
exit 11
