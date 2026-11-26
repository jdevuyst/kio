#!/bin/sh
# SUBJECT: TypeScript retains and renews returned namespace names by sealed history.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.ts-return-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext before.ts)
node "$scratch/host/check.mjs" "$scratch/workdir/out/ts/app.js" users_
cp "$scratch/host/readded.sig" "$scratch/workdir/app.sig.kio"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext after.ts)
node "$scratch/host/check.mjs" "$scratch/workdir/out/ts/app.js" users
