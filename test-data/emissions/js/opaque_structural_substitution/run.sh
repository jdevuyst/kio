#!/bin/sh
# SUBJECT: An independent JavaScript host extracts a complete structural payload from its opaque generic container.
# CONTRACT: specs/backends/js.md § Non-atomic host types
set -eu

scratch=$PWD
cp "$scratch/host/package.json" "$scratch/package.json"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
node "$scratch/host/consumer.mjs"
