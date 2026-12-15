#!/bin/sh
# SUBJECT: JS and TypeScript share retained-aware host naming and captured receivers.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext before.ts)
node "$scratch/host/check.mjs" "$scratch/workdir/out/ts/app.js" users_
cp "$scratch/host/same.sig" "$scratch/workdir/app.sig.kio"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext after.ts)
node "$scratch/host/check.mjs" "$scratch/workdir/out/ts/app.js" users
