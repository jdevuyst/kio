#!/bin/sh
# SUBJECT: A JavaScript host getter supplies each declared item once when the package is constructed.
set -eu

scratch=$PWD/workdir
cp -R host "$scratch/host"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/main.mjs"
