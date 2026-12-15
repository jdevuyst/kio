#!/bin/sh
set -u
cd workdir || exit 1
"$KIO_BIN" dep fetch >/dev/null || exit
printf 'fetch accepted\n'
"$KIO_BIN" check
