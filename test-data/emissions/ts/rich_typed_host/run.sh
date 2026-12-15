#!/bin/sh
# SUBJECT: A strict independently authored TypeScript host uses live HKT, rank-N, existential, and recursive facade relationships.
# CONTRACT: specs/backends/ts.md § Higher-kinded types
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

(
  cd "$scratch/host"
  tsc --strict --target ES2022 --module NodeNext --moduleResolution NodeNext \
    --rootDir . --outDir ../host-build consumer.ts
  node ../host-build/consumer.js
)
