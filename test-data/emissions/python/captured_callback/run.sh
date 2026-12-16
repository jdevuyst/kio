#!/bin/sh
# SUBJECT: A callback retains its original host when passed between two live instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

PYTHONPATH=workdir/out/python/src python3 -B host/driver.py
