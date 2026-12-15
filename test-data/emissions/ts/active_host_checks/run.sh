#!/bin/sh
# SUBJECT: Runtime diagnostics for a TypeScript host calling a mismatched plug-in.
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

tsc --strict --target ES2020 --module NodeNext --moduleResolution NodeNext --outDir built host/client.mts
node built/client.mjs
