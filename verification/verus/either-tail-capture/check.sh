#!/bin/sh
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
: "${VERUS:?set VERUS to the pinned verifier executable}"
: "${TMPDIR:?set TMPDIR to a writable temporary directory}"
exec python3 -B "$script_dir/check.py" "$VERUS"
