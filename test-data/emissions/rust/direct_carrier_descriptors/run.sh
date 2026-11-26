#!/bin/sh
# SUBJECT: Saturated nominal and parameterized-host value carriers are their own descriptors.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-direct-carrier.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
rustc --edition=2024 -F unsafe-code --crate-name direct_carrier --crate-type=rlib out/rust/src/lib.rs -o "$scratch/libdirect_carrier.rlib"
rustc --edition=2024 "$scratch/host/main.rs" --extern "direct_carrier=$scratch/libdirect_carrier.rlib" -o "$scratch/host-probe"
for file in wrong_host wrong_nominal_host; do
  if rustc --edition=2024 "$scratch/host/$file.rs" --extern "direct_carrier=$scratch/libdirect_carrier.rlib" -o "$scratch/$file" 2> "$scratch/$file.log"; then
    echo "different host selections unexpectedly match: $file" >&2
    exit 1
  fi
  grep -q 'mismatched types' "$scratch/$file.log"
done
"$scratch/host-probe"
