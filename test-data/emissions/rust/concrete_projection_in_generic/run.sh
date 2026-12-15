#!/bin/sh
# SUBJECT: A generic Kio body projects a concrete source nominal after opaque host storage.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
