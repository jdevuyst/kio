#!/bin/sh
# SUBJECT: Missing Python host functions report the exact selectors needed by the host record.
# CONTRACT: specs/backends/python.md § Host record contract and Item naming.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-missing-host.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
PYTHONPATH="$scratch/workdir/out/python/src" python3 "$scratch/host/driver.py"
