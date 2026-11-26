#!/bin/sh
# SUBJECT: A host's two directional adapters and root namespaces keep their sealed selectors across same-leaf and module collisions.
# CONTRACT: specs/backends/python.md § Host record contract.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-role-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export PYTHONPATH="$scratch/workdir/out/python/src" MYPYPATH="$scratch/workdir/out/python/src"
pyright --project pyrightconfig.json consumer.py > "$scratch/pyright.log" || { cat "$scratch/pyright.log" >&2; exit 1; }
mypy --strict --no-incremental --python-version 3.10 --cache-dir "$scratch/mypy" consumer.py > "$scratch/mypy.log" || { cat "$scratch/mypy.log" >&2; exit 1; }
python3 consumer.py
