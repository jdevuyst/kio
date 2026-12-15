#!/bin/sh
# SUBJECT: TypeScript hosts specialize type-only exports and use their exact returned callable types.
# CONTRACT: specs/backends/ts.md § Package API
set -eu

scratch=$PWD

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
(
  cd "$scratch/host"
  tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext consumer.ts
)
