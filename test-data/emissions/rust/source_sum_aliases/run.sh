#!/bin/sh
# SUBJECT: Rust source sum aliases name host and export types without changing the native Sum.
# CONTRACT: specs/backends/rust.md, Structural and nominal types.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust-sum-alias.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch"
rustc workdir/out/rust/src/lib.rs --edition=2024 --crate-name=contacts --crate-type=rlib --out-dir .
rustc host/main.rs --edition=2024 --extern contacts=libcontacts.rlib -o driver
./driver
grep -Eq 'fn lookup.*-> crate::shapes::contacts::LookupResult<Self>' workdir/out/rust/src/host.rs
grep -Eq 'fn find_contact.*-> crate::shapes::contacts::LookupResult<' workdir/out/rust/src/lib.rs
grep -Eq 'fn roundtrip.*shapes::contacts::LookupResult<.* -> .*shapes::contacts::LookupResult<' workdir/out/rust/src/lib.rs
grep -Eq 'pub type LookupResult.* = .*Sum<.*shapes::contacts::Contact<' workdir/out/rust/src/shapes.rs
grep -Eq 'fn anonymous.*Sum<.* -> .*Sum<' workdir/out/rust/src/lib.rs
if grep -q 'pub type LocalResult' workdir/out/rust/src/shapes.rs; then
  printf '%s\n' 'Rust published a private sum alias' >&2
  exit 1
fi
