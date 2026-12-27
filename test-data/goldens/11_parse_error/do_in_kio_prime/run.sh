#!/bin/sh
set -u
cd workdir || exit
# Locate the kio-prime binary as a sibling of the `kio` binary.
kio_prime="$(dirname "$KIO_BIN")/kio-prime"
"$kio_prime" check main.kio
