#!/bin/sh
# Check the pinned proofs and compare the Lean examples with both front ends.
set -eu
case "$#" in
  0) ;;
  1) [ "$1" = --model-only ] || { echo "usage: $0 [--model-only]" >&2; exit 2; } ;;
  *) echo "usage: $0 [--model-only]" >&2; exit 2 ;;
esac
case "${KIO:-}" in /*) ;; */*) export KIO="$PWD/$KIO" ;; esac
case "${KIO_PRIME:-}" in /*) ;; */*) export KIO_PRIME="$PWD/$KIO_PRIME" ;; esac
case "${KIO_LEAN:-}" in /*) ;; */*) export KIO_LEAN="$PWD/$KIO_LEAN" ;; esac
CDPATH='' cd -- "$(dirname -- "$0")/../.."
exec cargo run --quiet --locked --manifest-path verification/Cargo.toml -- lean "$@"
