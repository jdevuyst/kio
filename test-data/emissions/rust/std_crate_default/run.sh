#!/bin/sh
# SUBJECT: The std Cargo dependency uses a crate name that preserves the standard prelude.
# CONTRACT: specs/backends/rust.md § Output layout
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-std-crate.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cd "$scratch/host"
cargo run --offline --quiet
