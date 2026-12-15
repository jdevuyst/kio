#!/bin/sh
# SUBJECT: An independent Rust host implements a never-returning method and uses a sum with an uninhabited alternative.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cargo run --offline --quiet --manifest-path "$scratch/host/Cargo.toml"
