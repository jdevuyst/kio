#!/bin/sh
# SUBJECT: A TypeScript library publishes inferred results and reuses them in a separately checked client.
# CONTRACT: specs/backends/ts.md § Structural and nominal types
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
(
  cd "$scratch/host/other"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
tsc --strict --target es2020 --module nodenext --moduleResolution nodenext --declaration --emitDeclarationOnly --outDir types host/library.mts
tsc --strict --target es2020 --module nodenext --moduleResolution nodenext --noEmit host/client.mts
