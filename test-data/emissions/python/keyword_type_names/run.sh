#!/bin/sh
# SUBJECT: A Python keyword produced by casing a package brand or source type remains importable and preserves a generic callback.
# CONTRACT: specs/backends/python.md § Item naming
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-keyword-types.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
PYTHONPATH=../workdir/out/python/src python3 consumer.py
pyright --project pyrightconfig.json consumer.py >&2
MYPYPATH=../workdir/out/python/src mypy --strict --python-version 3.10 \
  --cache-dir="$scratch/mypy-cache" consumer.py >&2
