#!/bin/sh
# Validate the diagnostic handbook against the compiler's code registries.
set -eu
SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
exec python3 "$SCRIPT_DIR/handbook-inventory.py"
