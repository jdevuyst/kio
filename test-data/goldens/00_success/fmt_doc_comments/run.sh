#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
cp -r workdir/. "$work/" || exit
cd "$work" || exit
"$KIO_BIN" fmt >/dev/null || exit
cat src/fmt_doc_comments.kio || exit
cat src/fmt_doc_comments/main.kio || exit
cat fmt_doc_comments.pkg.kio || exit
"$KIO_BIN" fmt >/dev/null || exit
cat src/fmt_doc_comments.kio || exit
cat src/fmt_doc_comments/main.kio || exit
cat fmt_doc_comments.pkg.kio || exit
