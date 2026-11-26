#!/bin/sh
# SUBJECT: Generic identity accepts native Rust values and closures.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-identity.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
