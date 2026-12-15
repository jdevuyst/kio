#!/bin/sh
cd workdir || exit 1
"$KIO_BIN" build --pkg app web --pkg other absent
