#!/bin/sh
set -u
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX") || exit
cd "$work" || exit
"$KIO_BIN" check
