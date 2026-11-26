#!/bin/sh
# SUBJECT: A sealed inline stage and its authoring class keep their names when a later written alias collides.
# CONTRACT: specs/backends/python.md § Readable type views
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-stage-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
pyright --project pyrightconfig.json consumer.py >&2
MYPYPATH=../workdir/out/python/src mypy --strict --python-version 3.10 \
  --no-incremental --cache-dir="$scratch/mypy-cache" consumer.py >&2
PYTHONPATH=../workdir/out/python/src python3 consumer.py
