#!/bin/sh
# SUBJECT: Distinct host paths retain their own generic protocol identities.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-host-variance.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export PYTHONPATH="$scratch/workdir/out/python/src"
export MYPYPATH="$PYTHONPATH"
pyright --project pyrightconfig.json consumer.py > pyright.log 2>&1 || { cat pyright.log >&2; exit 1; }
mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy-package" -p app > mypy-package.log 2>&1 || { cat mypy-package.log >&2; exit 1; }
mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" consumer.py > mypy.log 2>&1 || { cat mypy.log >&2; exit 1; }
python3 consumer.py
