#!/bin/sh
# SUBJECT: A Rust host reaches same-leaf aliases through their exact public module namespaces.
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
