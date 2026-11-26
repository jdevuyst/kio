#!/bin/sh
# SUBJECT: Capturing a split function beneath a universal binder takes one product; selecting it back restores the split call.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-captured-function-arity.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
rustc --edition=2024 --crate-name=contacts --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
rustc --edition=2024 "$scratch/host/main.rs" --extern "contacts=$scratch/libcontacts.rlib" -o "$scratch/driver"
"$scratch/driver"
