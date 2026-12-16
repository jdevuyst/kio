#!/bin/sh
# SUBJECT: A callback retains its original host when passed between two live instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

tsc --strict --target ES2020 --module NodeNext --moduleResolution NodeNext --outDir built host/driver.mts
node built/driver.mjs
