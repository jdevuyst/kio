#!/bin/sh
# SUBJECT: Python role adapters, opaque objects and mutations during host calls.
set -eu

scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

PYTHONPATH=workdir/out/python/src python3 -B host/client.py
