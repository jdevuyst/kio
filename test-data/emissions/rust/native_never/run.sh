#!/bin/sh
# SUBJECT: The Rust public facade and manifest use the native never type and its minimum compiler version.
# CONTRACT: specs/backends/rust.md § Language version.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.rust.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
grep -qF 'rust-version = "1.100"' out/rust/Cargo.toml
grep -qF 'type Facade = !;' out/rust/src/shapes.rs
grep -qF -e '-> !' out/rust/src/host.rs
grep -qF ', !>' out/rust/src/lib.rs
(cd out/rust && cargo check --offline --quiet)
