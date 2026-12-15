#!/bin/sh
# SUBJECT: A Python host supplies only current bindings after sealed host-function removals and reaches the live export.
# CONTRACT: specs/backends/python.md § Deprecated host items
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

PYTHONPATH="$scratch/workdir/out/python/src" \
  python3 "$scratch/host/host_driver.py"
