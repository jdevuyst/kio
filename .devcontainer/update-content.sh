#!/bin/sh
# Refresh the checkout tools during a prebuild or content update.
# Leave test compilation to the first run of the selected tests.
set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
cd "$SCRIPT_DIR/.."
ci=$(sh ci/bootstrap.sh)
"$ci" toolchain install --minimal
KIO_DEVCONTAINER_CI="$ci" sh "$SCRIPT_DIR/refresh-kio.sh"
