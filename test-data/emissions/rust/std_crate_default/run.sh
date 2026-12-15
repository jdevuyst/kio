#!/bin/sh
# SUBJECT: The std Cargo dependency uses a crate name that preserves the standard prelude.
# CONTRACT: specs/backends/rust.md § Output layout
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
cargo run --offline --quiet
