#!/bin/sh
# SUBJECT: A removed host signature keeps its historical public type-only alias.
# CONTRACT: specs/versioning.md § Deprecated host items.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext check.ts)
node "$scratch/host/check.mjs"
