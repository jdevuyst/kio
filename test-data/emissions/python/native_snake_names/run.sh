#!/bin/sh
# SUBJECT: Python native snake-case names are usable and typed through the host interface.
# CONTRACT: specs/backends/python.md § Host record contract, Typed stub, and Item naming.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-snake.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export PYTHONPATH="$scratch/workdir/out/python/src" MYPYPATH="$scratch/workdir/out/python/src"
if ! pyright --project pyrightconfig.json consumer.py >pyright-positive.log 2>&1; then
  cat pyright-positive.log >&2; exit 1
fi
if ! mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" consumer.py >mypy-positive.log 2>&1; then
  cat mypy-positive.log >&2; exit 1
fi
if pyright --project pyrightconfig.json negative.py >pyright-negative.log 2>&1; then
  printf 'pyright accepted invalid old-style callable\n' >&2; exit 1
fi
if mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" negative.py >mypy-negative.log 2>&1; then
  printf 'mypy accepted invalid old-style callable\n' >&2; exit 1
fi
grep -q 'roundTrip' pyright-negative.log
grep -q 'roundTrip' mypy-negative.log
grep -q 'kio_lift' pyright-negative.log
grep -q 'kio_lift' mypy-negative.log
python3 consumer.py
