#!/bin/sh
# SUBJECT: Exact constructor application identity survives a later colliding source row alias.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
rustc --edition=2024 --crate-name=contacts --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
rustc --edition=2024 "$scratch/host/main.rs" --extern "contacts=$scratch/libcontacts.rlib" -o "$scratch/driver"
"$scratch/driver"
