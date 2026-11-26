#!/bin/sh
# SUBJECT: Two generated local libraries are consumed together through the native package manager.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.native-packages.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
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
node main.js
