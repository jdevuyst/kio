#!/bin/sh
# SUBJECT: Python host and export keyword-stem callables retain distinct typed methods and execute through the public interface.
# CONTRACT: specs/backends/python.md § Host record contract, Typed stub, and Item naming.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-keyword.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export PYTHONPATH="$scratch/workdir/out/python/src"
export MYPYPATH="$PYTHONPATH"
if ! pyright --project pyrightconfig.json consumer.py > pyright-positive.log 2>&1; then
  cat pyright-positive.log >&2; exit 1
fi
if ! mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" consumer.py > mypy-positive.log 2>&1; then
  cat mypy-positive.log >&2; exit 1
fi
if pyright --project pyrightconfig.json negative.py > pyright-negative.log 2>&1; then
  printf 'pyright accepted invalid keyword calls\n' >&2; exit 1
fi
if mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" negative.py > mypy-negative.log 2>&1; then
  printf 'mypy accepted invalid keyword calls\n' >&2; exit 1
fi
if [ "$(grep -c ' - error: ' pyright-negative.log || true)" -ne 3 ] ||
   [ "$(grep -c ': error:' mypy-negative.log || true)" -ne 3 ]; then
  cat pyright-negative.log mypy-negative.log >&2; exit 1
fi
for line in 10 11 12; do
  if ! grep -Eq "negative.py:$line:[0-9]+ - error:" pyright-negative.log ||
     ! grep -q "negative.py:$line: error:" mypy-negative.log; then
    cat pyright-negative.log mypy-negative.log >&2; exit 1
  fi
done
python3 consumer.py
