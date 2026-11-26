#!/bin/sh
# SUBJECT: Package handles and escaped callbacks retain their original host instance.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-context.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/workdir/host"
cp -R host "$scratch/workdir/threadsafe/host"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --manifest-path "$scratch/workdir/host/Cargo.toml"
(
  cd "$scratch/workdir/threadsafe"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
cargo run --offline --quiet --features threadsafe --manifest-path "$scratch/workdir/threadsafe/host/Cargo.toml"
