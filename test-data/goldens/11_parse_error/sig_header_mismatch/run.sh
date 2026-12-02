#!/bin/sh
# Reconciliation #3 — package-name coherence for `*.sig.kio`. The
# changelog header `sig <pkg> v(N);` must name the package
# (`app`), mirroring module-name coherence and the package-file stem
# check. Here the header says `wrong`, so `kio sig` rejects the file at
# the parse tier (exit 11) before any contract comparison runs.
set -u
cd workdir || exit 1
"$KIO_BIN" sig status
