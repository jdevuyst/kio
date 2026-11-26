#!/bin/sh
# SUBJECT: Python exported keyword names preserve sealed allocation across removal and start a new episode on re-add.
# CONTRACT: specs/backends/python.md § Item naming.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-export-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export PYTHONPATH="$scratch/workdir/out/python/src"
export MYPYPATH="$PYTHONPATH"
pyright --project pyrightconfig.json consumer.py > pyright.log 2>&1 || { cat pyright.log >&2; exit 1; }
mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" consumer.py > mypy.log 2>&1 || { cat mypy.log >&2; exit 1; }
if pyright --project pyrightconfig.json negative.py > negative.log 2>&1; then
  printf 'pyright accepted an invalid exported call\n' >&2; exit 1
fi
if [ "$(grep -c ' - error: ' negative.log || true)" -ne 1 ]; then
  cat negative.log >&2; exit 1
fi
python3 consumer.py
cp readded.sig "$scratch/workdir/app.sig.kio"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
pyright --project pyrightconfig.json readded.py > pyright-readded.log 2>&1 || { cat pyright-readded.log >&2; exit 1; }
mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" readded.py > mypy-readded.log 2>&1 || { cat mypy-readded.log >&2; exit 1; }
python3 readded.py
cp same_generation.sig "$scratch/workdir/app.sig.kio"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
pyright --project pyrightconfig.json readded.py > pyright-same-generation.log 2>&1 || { cat pyright-same-generation.log >&2; exit 1; }
mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" readded.py > mypy-same-generation.log 2>&1 || { cat mypy-same-generation.log >&2; exit 1; }
python3 readded.py
