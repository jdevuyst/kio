#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" fmt --check src/main.kio
