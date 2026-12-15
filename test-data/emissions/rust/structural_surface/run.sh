#!/bin/sh
# SUBJECT: Rust hosts construct, return, and inspect binary and n-ary structural values through canonical right-nested Product and Sum facades.
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
