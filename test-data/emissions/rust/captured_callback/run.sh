#!/bin/sh
# SUBJECT: A callback retains its original host when relayed through nested calls between instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

cargo run --offline --quiet --manifest-path host/Cargo.toml
