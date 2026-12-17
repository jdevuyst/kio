#!/bin/sh
set -eu
: "${VERUS:?set VERUS to the pinned verifier executable}"
exec python3 -B "$(dirname -- "$0")/check.py" "$VERUS"
