#!/bin/sh
# SUBJECT: A generic Kio body projects a concrete source nominal after opaque host storage.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-generic-projection.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
