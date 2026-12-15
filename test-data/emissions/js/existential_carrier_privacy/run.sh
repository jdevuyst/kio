#!/bin/sh
# SUBJECT: A JavaScript host can exchange an existential between instances of one artifact and open it only through its staged public projector; separate artifacts cannot open it.
# CONTRACT: specs/backends/js.md § Structural and nominal types
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
node "$scratch/host/consumer.mjs"
