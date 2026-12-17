#!/bin/sh
# SUBJECT: A callback retains its original host when relayed through nested calls between instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

PYTHONPATH=workdir/out/python/src python3 -B host/driver.py
