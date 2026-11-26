#!/bin/sh
# SUBJECT: public source type aliases remain available in the TypeScript type catalog.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.ts-source-alias.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext check.ts)
node "$scratch/host/check.mjs"
