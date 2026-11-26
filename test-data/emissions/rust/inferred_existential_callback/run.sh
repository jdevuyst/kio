#!/bin/sh
# SUBJECT: An inferred existential callback result crosses another rank-N site and returns to an ordinary nullary argument.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.inferred-existential-callback.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
rustc --edition=2024 --crate-name=contacts --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
rustc --edition=2024 "$scratch/host/main.rs" --extern "contacts=$scratch/libcontacts.rlib" -o "$scratch/driver"
"$scratch/driver"
