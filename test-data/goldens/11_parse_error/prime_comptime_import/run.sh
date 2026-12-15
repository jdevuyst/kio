#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" check || exit
kio-prime check
