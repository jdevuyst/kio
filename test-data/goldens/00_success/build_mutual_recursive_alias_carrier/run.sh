#!/bin/sh
set -u
cd workdir || exit
"$KIO_BIN" build "$KIO_TARGET" || exit

if [ "$KIO_TARGET" = rust ]; then
  "$KIO_RUNNER" --protocol compile-only "out/$KIO_TARGET" || {
    printf 'emitted Rust crate failed compile-only runner\n' >&2
    exit 1
  }
fi
