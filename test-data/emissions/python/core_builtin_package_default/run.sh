#!/bin/sh
# SUBJECT: A package named time has its own import beside the portable CPython built-in.
# CONTRACT: specs/backends/python.md § Output layout
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
PYTHONPATH=../workdir/out/python/src python3 -S consumer.py
