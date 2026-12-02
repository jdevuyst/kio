#!/bin/sh
# SUBJECT: An independent Rust host implements a never-returning method and uses a sum with an uninhabited alternative.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
