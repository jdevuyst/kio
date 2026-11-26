#!/bin/sh
# SUBJECT: A public product parameter can share the name of an internal package accessor.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.source-parameter-labels.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
rustc --edition=2024 --crate-name=labels --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
rustc --edition=2024 "$scratch/host/main.rs" --extern "labels=$scratch/liblabels.rlib" -o "$scratch/driver"
"$scratch/driver"
