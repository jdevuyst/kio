#!/bin/sh
# SUBJECT: The public facade uses the native never type at its stated Rust baseline, with no unreachable code.
# CONTRACT: specs/backends/rust.md § Language version.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
grep -qF 'rust-version = "1.100"' out/rust/Cargo.toml
grep -qF 'type Facade = !;' out/rust/src/shapes.rs
grep -qF -e '-> !' out/rust/src/host.rs
grep -qF ', !>' out/rust/src/lib.rs
(cd out/rust && cargo rustc --offline --quiet --lib -- -F unreachable-code)
