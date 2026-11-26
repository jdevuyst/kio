#!/bin/sh
# SUBJECT: Specialized callables survive opaque generic storage and relay while private projectors enforce exact nominal ownership.
# CONTRACT: specs/backends/python.md, FFI surface.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.python-specialized-callable.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"

for package in . peer; do
  (
    cd "$package"
    "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  )
done

(
  cd "$scratch/host"
  if ! pyright --project pyrightconfig.json consumer.py >pyright.log 2>&1; then
    cat pyright.log >&2
    exit 1
  fi
  if pyright --project pyrightconfig.json visibility_negative.py >negative.log 2>&1; then
    printf 'private nominal operations unexpectedly type-checked\n' >&2
    exit 1
  fi
  for member in 'get' 'mk' 'payload'; do
    grep -Fq "Cannot access attribute \"$member\"" negative.log || { cat negative.log >&2; exit 1; }
  done
  PYTHONPATH=../workdir/out/python/src:../workdir/peer/out/python/src python3 consumer.py
)
