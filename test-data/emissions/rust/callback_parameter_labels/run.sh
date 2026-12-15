#!/bin/sh
# SUBJECT: Rust FFI helper names use source labels and positional fallback.
set -eu

scratch=$PWD

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch"
rustc workdir/out/rust/src/lib.rs --edition=2024 --crate-name=contacts --crate-type=rlib --out-dir .
rustc host/main.rs --edition=2024 --extern contacts=libcontacts.rlib -o driver
./driver
