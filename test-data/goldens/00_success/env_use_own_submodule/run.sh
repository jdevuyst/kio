#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" build "$KIO_TARGET" || exit

# Real Haskell coverage: GHC-compile the emitted module under the
# `compile-only` contract; an emitted-Haskell type error fails the build.
# The other targets remain emit-checked (`kio build`), while the Rust-specific
# white-box assertions below stay gated to Rust.
if [ "$KIO_TARGET" = haskell ]; then
  "$KIO_RUNNER" --protocol compile-only "out/$KIO_TARGET" || exit
fi
