#!/bin/sh
# SUBJECT: Python host-owner naming preserves sealed allocation and dynamic host lookup.
# CONTRACT: specs/backends/README.md § Public-name allocation.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-host-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
export PYTHONPATH="$scratch/workdir/out/python/src"
export MYPYPATH="$PYTHONPATH"
check_host() {
  pyright --project pyrightconfig.json "$1" > pyright.log 2>&1 || { cat pyright.log >&2; exit 1; }
  mypy --strict --python-version 3.10 --no-incremental --cache-dir "$scratch/mypy" "$1" > mypy.log 2>&1 || { cat mypy.log >&2; exit 1; }
  python3 "$1"
}
check_host older.py
cp same.sig "$scratch/workdir/app.sig.kio"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
check_host same.py
cp readded.sig "$scratch/workdir/app.sig.kio"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
check_host same.py
