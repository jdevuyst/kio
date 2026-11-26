#!/bin/sh
# SUBJECT: Python's public package re-exports an affixed nominal type and a checker-only result while keeping its implementation TypeVar private.
# CONTRACT: specs/backends/python.md § Typed stub.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-affixed-exports.XXXXXX")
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
if pyright --project pyrightconfig.json private.py > "$scratch/private.log"; then
  echo 'private TypeVar was importable from the generated package' >&2; exit 1
fi
grep -Fq '"_Text" is unknown import symbol' "$scratch/private.log" || { cat "$scratch/private.log" >&2; exit 1; }
if mypy --strict --no-incremental --python-version 3.10 --cache-dir "$scratch/mypy" private.py > "$scratch/private-mypy.log"; then
  echo 'mypy accepted the private TypeVar import' >&2; exit 1
fi
grep -Fq 'has no attribute "_Text"' "$scratch/private-mypy.log" || { cat "$scratch/private-mypy.log" >&2; exit 1; }
