#!/bin/sh
# SUBJECT: One Cargo client calls two builds of the same Kio package through distinct library crates.
# CONTRACT: specs/backends/rust.md, Add the crate as a dependency.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build
)
cargo run --offline --quiet --manifest-path host/Cargo.toml
