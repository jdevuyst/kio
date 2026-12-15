#!/bin/sh
# SUBJECT: Boolean selection preserves exact host objects and their tags through inline operands, opaque callbacks, and eager thunk factories.
# CONTRACT: specs/backends/python.md § Host record contract; shared Boolean operand semantics.
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)
PYTHONPATH="$scratch/workdir/out/python/src" python3 "$scratch/host/driver.py"
