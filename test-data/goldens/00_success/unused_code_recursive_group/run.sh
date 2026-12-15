#!/bin/sh
set -eu
cd workdir
"$KIO_BIN" check --deny-warnings
