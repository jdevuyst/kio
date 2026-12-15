#!/bin/sh
# SUBJECT: JavaScript host paths preserve retained naming and captured receivers.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs" "$scratch/workdir/out/js/app.js" users_
cp "$scratch/host/same.sig" "$scratch/workdir/app.sig.kio"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs" "$scratch/workdir/out/js/app.js" users
