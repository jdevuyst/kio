#!/bin/sh
# SUBJECT: A live named row alias can establish its Python module selector before a later callable competes for it.
# CONTRACT: specs/backends/README.md § Public-name allocation; specs/backends/python.md § Item naming.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-row-alias-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"

check_host() {
  (
    cd "$scratch/host"
    pyright --project pyrightconfig.json "$1" > pyright.log 2>&1 || { cat pyright.log >&2; exit 1; }
    PYTHONPATH=../workdir/out/python/src python3 "$1"
  )
}

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
check_host before.py

cp "$scratch/host/removed.sig" row_history.sig.kio
printf 'mod api/child;\n' > api/child.kio
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
check_host after.py

cd "$scratch/host"
if pyright --project pyrightconfig.json removed.py > negative.log 2>&1; then
  printf 'the removed row alias still type-checks\n' >&2
  exit 1
fi
grep -Fq 'Cannot access attribute "child"' negative.log || { cat negative.log >&2; exit 1; }
