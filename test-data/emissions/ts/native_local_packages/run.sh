#!/bin/sh
# SUBJECT: Two generated local libraries are consumed together through the native package manager.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
(
  cd "$scratch/host/beta"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
npm_config_cache="$scratch/npm-cache" npm install --offline --ignore-scripts --no-audit --no-fund >/dev/null
tsc --strict --module nodenext --target es2020 --outDir dist main.ts
node dist/main.js
