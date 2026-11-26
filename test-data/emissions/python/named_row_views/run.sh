#!/bin/sh
# SUBJECT: Typed named field views preserve opaque transport and exact directional authority.
# CONTRACT: specs/backends/python.md, FFI surface.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-named-row.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

cd "$scratch/host"
if ! pyright --project pyrightconfig.json consumer.py >pyright.log 2>&1; then
  cat pyright.log >&2
  exit 1
fi
if pyright --project pyrightconfig.json negative.py >negative.log 2>&1; then
  printf 'invalid row view operations unexpectedly type-checked\n' >&2
  exit 1
fi
grep -Fq 'Cannot access attribute "payload"' negative.log || { cat negative.log >&2; exit 1; }
for line in 3 4 5 6 7 8 9; do
  grep -Eq "negative.py:${line}:[0-9]+ - error:" negative.log || { cat negative.log >&2; exit 1; }
done
PYTHONPATH=../workdir/out/python/src python3 consumer.py
