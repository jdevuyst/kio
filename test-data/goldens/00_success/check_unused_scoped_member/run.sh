#!/bin/sh
set -eu
cd workdir
"$KIO_BIN" check
status=0
"$KIO_BIN" check --deny-warnings || status=$?
[ "$status" -eq 90 ]
"$KIO_BIN" check --deny-warnings --ignore-warning unused-scoped-declaration
