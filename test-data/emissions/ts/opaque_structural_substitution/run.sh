#!/bin/sh
# SUBJECT: An invariant TypeScript host container preserves direct and substituted product/sum types and their complete payloads.
# CONTRACT: specs/backends/ts.md § Non-atomic host types
set -eu

scratch=$PWD

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
(
  cd "$scratch/host"
  tsc --strict --target ES2022 --module NodeNext --moduleResolution NodeNext \
    --rootDir . --outDir ../host-build consumer.mts
  node ../host-build/consumer.mjs
)
