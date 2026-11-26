#!/bin/sh
# SUBJECT: A nominal with an unsaturated higher-kinded head keeps its exact saturated descriptor.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.higher-kinded-nominal-head.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
rustc --edition=2024 --crate-name=head --crate-type=rlib out/rust/src/lib.rs --out-dir "$scratch"
rustc --edition=2024 "$scratch/host/main.rs" --extern "head=$scratch/libhead.rlib" -o "$scratch/driver"
"$scratch/driver"
