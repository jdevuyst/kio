#!/bin/sh
set -eu
: "${VERUS:?set VERUS to the pinned verifier executable}"
: "${TMPDIR:?set TMPDIR to a writable temporary directory}"
exec python3 "$(dirname -- "$0")/check.py" "$VERUS"
