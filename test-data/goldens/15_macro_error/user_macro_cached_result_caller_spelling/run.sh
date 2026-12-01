#!/bin/sh
# Cross-module memo verification must preserve caller-specific diagnostics.
set -u
cd workdir || exit
RAYON_NUM_THREADS=1 KIO_DEBUG_MEMO_VERIFY=1 "$KIO_BIN" --no-cache check
