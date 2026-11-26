#!/bin/sh
# SUBJECT: A contextual Python lookup result and a younger source type share one historical module namespace.
# CONTRACT: specs/backends/python.md § Readable type views and § Item naming
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-source-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
check_host() (
  cd "$scratch/host"
  pyright --project pyrightconfig.json "$1" >&2
  MYPYPATH=../workdir/out/python/src mypy --strict --python-version 3.10 \
    --cache-dir="$scratch/mypy-cache" "$1" >&2
  PYTHONPATH=../workdir/out/python/src python3 "$1"
)
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
check_host before.py
cp "$scratch/host/removed.sig" source_history.sig.kio
sed '/^host fn lookup/,$d' api.kio > api.kept
mv api.kept api.kio
"$KIO_BIN" build "$KIO_TARGET"
check_host after.py

cd "$scratch/host"
if pyright --project pyrightconfig.json removed.py > removed.log 2>&1; then
  echo "removed annotation imports still type-check" >&2
  exit 1
fi
for name in LookupResult KioNewtype_later__LookupResult; do
  grep -Fq "\"$name\" is unknown import symbol" removed.log || { cat removed.log >&2; exit 1; }
done
