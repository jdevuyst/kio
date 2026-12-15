#!/bin/sh
# SUBJECT: JavaScript returned namespaces retain and renew names by sealed history.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs" "$scratch/workdir/out/js/app.js" users_
cp "$scratch/host/readded.sig" "$scratch/workdir/app.sig.kio"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs" "$scratch/workdir/out/js/app.js" users
