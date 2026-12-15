#!/bin/sh
set -u
cd workdir || exit 1
"$KIO_BIN" dep fetch >/dev/null || exit
"$KIO_BIN" check >/dev/null || exit
printf 'scoped import routes preserved\n'
