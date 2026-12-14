#!/bin/sh
set -eu
SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
# shellcheck disable=SC1091
. "$SCRIPT_DIR/../../infra/python.sh"
exec "$CI_PYTHON" "$SCRIPT_DIR/handbook-inventory-selftest.py"
