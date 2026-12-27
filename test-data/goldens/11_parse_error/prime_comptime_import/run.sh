#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" check main.kio || exit
kio-prime check main.kio
