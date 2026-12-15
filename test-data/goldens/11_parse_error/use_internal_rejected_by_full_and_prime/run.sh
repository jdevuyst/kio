#!/bin/sh
set -u

kio_prime="$(dirname "$KIO_BIN")/kio-prime"
cd workdir || exit

"$KIO_BIN" check
full_status=$?
"$kio_prime" check
prime_status=$?

if [ "$full_status" -ne 11 ] || [ "$prime_status" -ne 11 ]; then
  exit 1
fi
exit 11
