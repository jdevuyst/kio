#!/bin/sh
# A use of the forwarded constructor keeps that member live across modules.
# Check the advisory and strict command on the same package.
set -eu
cd workdir
"$KIO_BIN" check
status=0
"$KIO_BIN" check --deny-warnings || status=$?
[ "$status" -eq 90 ]
"$KIO_BIN" check --deny-warnings --ignore-warning unused-scoped-declaration
