#!/bin/sh
# Run all Verus subjects or name individual subject directories.
set -eu
case "${KIO:-}" in ""|/*) ;; *) export KIO="$PWD/$KIO" ;; esac
case "${KIO_PRIME:-}" in ""|/*) ;; *) export KIO_PRIME="$PWD/$KIO_PRIME" ;; esac
case "${VERUS:-}" in /*) ;; */*) export VERUS="$PWD/$VERUS" ;; esac
CDPATH='' cd -- "$(dirname -- "$0")/../.."
exec cargo run --quiet --locked --manifest-path verification/Cargo.toml -- verus "$@"
