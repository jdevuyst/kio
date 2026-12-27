#!/bin/sh
set -u
cd workdir || exit
kio_prime="$(dirname "$KIO_BIN")/kio-prime"
"$kio_prime" check main.kio
