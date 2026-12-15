#!/bin/sh
# SUBJECT: Canonical Boolean macro/operator bodies serialize direct conditional children, with no inline branch function objects and retained opaque callback calls.
# CONTRACT: evidence/backend-performance.md § Boolean operand recovery; shared strict Boolean selection.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
python3 "$scratch/inspect.py" out/python/src
