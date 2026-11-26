#!/bin/sh
# SUBJECT: Generic native values compose with opaque host storage and typed Kio consumers.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-storage.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
