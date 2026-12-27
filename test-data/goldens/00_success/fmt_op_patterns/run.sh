#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
# Preserve the declared module suffix while formatting a scratch copy.
mkdir -p "$work/fmt_op_patterns" || exit
cp workdir/src/fmt_op_patterns/main.kio "$work/fmt_op_patterns/main.kio" || exit
cd "$work" || exit
"$KIO_BIN" fmt fmt_op_patterns/main.kio >/dev/null || exit
cat fmt_op_patterns/main.kio
"$KIO_BIN" fmt fmt_op_patterns/main.kio >/dev/null || exit
cat fmt_op_patterns/main.kio
