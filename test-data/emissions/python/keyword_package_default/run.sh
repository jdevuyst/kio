#!/bin/sh
# SUBJECT: A source package named after a Python keyword has a readable import.
# CONTRACT: specs/backends/python.md § Output layout
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
PYTHONPATH=../workdir/out/python/src python3 consumer.py
