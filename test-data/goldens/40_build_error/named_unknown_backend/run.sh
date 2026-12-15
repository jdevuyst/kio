#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" build js --skip-unsupported-targets
