#!/bin/sh
# wasm-pack runs Cargo itself. Both the Node tests and the website build
# must enter the same compiler queue before starting it.
set -eu
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
if [ "$(uname -s)" = Darwin ] && [ "$(uname -m)" = arm64 ]; then
  # The pinned Intel wasm-pack runs under Rosetta. Resolve the native SDK
  # and tools now so the cc shim does not request Intel developer libraries.
  if [ -z "${SDKROOT:-}" ]; then
    SDKROOT=$(xcrun --sdk macosx --show-sdk-path)
    export SDKROOT
  fi
  clang=$(xcrun --find clang)
  export PATH="${clang%/*}:$PATH"
fi

if [ "${KIO_CI_SERIALIZE_CARGO:-}" = 1 ]; then
  exec sh "$script_dir/schedule.sh" --resource cargo -- \
    sh "$script_dir/schedule.sh" --resource compiler -- wasm-pack "$@"
fi
exec sh "$script_dir/schedule.sh" --resource compiler -- wasm-pack "$@"
