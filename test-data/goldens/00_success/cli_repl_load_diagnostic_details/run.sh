#!/bin/sh
set -eu
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")
cp workdir/main.kio "$work/main.kio"
(
    cd "$work"
    printf '%s\n' ':enter main' ':quit' | "$KIO_BIN" repl >stdout 2>stderr
)
cmp workdir/main.kio "$work/main.kio"
for stream in stdout stderr; do
    grep -q 'help:.*unit type' "$work/$stream"
    # shellcheck disable=SC2016 # Backticks delimit the literal replacement text.
    grep -q 'suggestion:.*replace with `[[:space:]]*\.[[:space:]]*`' "$work/$stream"
    grep -q 'fn value(x: ())' "$work/$stream"
done
printf '%s\n' 'REPL startup and load preserve diagnostic details'
