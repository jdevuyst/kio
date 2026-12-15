#!/bin/sh
# SUBJECT: Independently emitted JavaScript callables preserve type stages, shared structural values, opaque transport, and authorized nominal payload access.
# CONTRACT: specs/backends/js.md § Carve-outs
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
(
  cd "$scratch/workdir/foreign"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
node "$scratch/host/consumer.mjs"
