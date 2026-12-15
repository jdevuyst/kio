#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
cp -r workdir/. "$work/" || exit
cd "$work" || exit
"$KIO_BIN" fmt >/dev/null || exit
cat fmt_doc_comments.kio
cat fmt_doc_comments/main.kio
cat fmt_doc_comments.pkg.kio
"$KIO_BIN" fmt >/dev/null || exit
cat fmt_doc_comments.kio
cat fmt_doc_comments/main.kio
cat fmt_doc_comments.pkg.kio
