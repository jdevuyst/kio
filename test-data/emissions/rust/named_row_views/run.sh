#!/bin/sh
# SUBJECT: Source row aliases and their views preserve canonical Rust products and nominal visibility.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-row-views.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
grep -Eq 'fn lookup.*shapes::contacts::Contact<Self>' out/rust/src/host.rs
grep -Eq 'fn find_contact.*shapes::contacts::Contact<' out/rust/src/lib.rs
grep -Eq 'fn use_peers.*shapes::contacts::Contact<.*shapes::contacts::Person<.* -> .*shapes::contacts::Person<' out/rust/src/lib.rs
grep -Eq 'fn keep_tail.*Product<\(\), .*shapes::contacts::Contact<.* -> .*Product<\(\), .*shapes::contacts::Contact<' out/rust/src/lib.rs
grep -Eq 'fn keep_note.*shapes::contacts::WithNote<.* -> .*shapes::contacts::WithNote<' out/rust/src/lib.rs
grep -Eq 'fn keep_nested.*shapes::contacts::WithNote<.*shapes::contacts::Contact<.* -> .*shapes::contacts::WithNote<.*shapes::contacts::Person<' out/rust/src/lib.rs
grep -Eq 'fn keep_value.*shapes::contacts::WithValue<.* -> .*shapes::contacts::WithValue<' out/rust/src/lib.rs
grep -Eq 'fn mk.*shapes::contacts::Contact<' out/rust/src/shapes.rs
grep -Eq 'fn get.*shapes::contacts::Contact<' out/rust/src/shapes.rs
grep -Eq 'type Output.*shapes::contacts::Contact<' out/rust/src/ffi.rs
cd "$scratch"
rustc workdir/out/rust/src/lib.rs --edition=2024 --crate-name=contacts --crate-type=rlib --out-dir .
rustc host/main.rs --edition=2024 --extern contacts=libcontacts.rlib -o driver
./driver
for entry in read_only write_only; do
  if rustc "host/$entry.rs" --edition=2024 --extern contacts=libcontacts.rlib --crate-type=lib --emit=metadata 2> "$entry.log"; then
    printf '%s\n' "restricted row view admitted $entry" >&2
    exit 1
  fi
  grep -q 'the trait bound' "$entry.log"
done
