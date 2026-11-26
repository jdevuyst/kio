#!/bin/sh
# SUBJECT: Rust signatures name source-owned rows and contextual polymorphic occurrences, including an anonymous field and an existential continuation.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-rank-signatures.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
src=out/rust/src
grep -F 'value: crate::ffi::env::contacts::visit::Value<X>' "$src/host.rs" >/dev/null
grep -F 'value: crate::ffi::exp::contacts::relay::Value) -> crate::ffi::exp::contacts::relay::Output' "$src/lib.rs" >/dev/null
grep -F 'crate::ffi::exp::contacts::anonymous::RowField2>' "$src/lib.rs" >/dev/null
grep -F 'row: crate::shapes::contacts::Entry<__KioHost>) -> crate::shapes::contacts::Entry<__KioHost>' "$src/lib.rs" >/dev/null
grep -F 'continuation: crate::ffi::exp::contacts::Packed::get::Continuation<' "$src/shapes.rs" >/dev/null
rustc --edition=2024 --crate-name=contacts --crate-type=rlib "$src/lib.rs" --out-dir "$scratch"
echo 'contextual callback signatures'
