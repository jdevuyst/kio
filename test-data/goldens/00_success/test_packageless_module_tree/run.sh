#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" test identity.kio
