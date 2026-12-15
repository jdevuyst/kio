#!/bin/sh
# SUBJECT: A package named sys can be imported without replacing the interpreter module.
# CONTRACT: specs/backends/python.md § Output layout
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
PYTHONPATH=../workdir/out/python/src python3 consumer.py
