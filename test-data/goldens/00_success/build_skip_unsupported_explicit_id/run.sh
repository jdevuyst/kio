#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/golden.skip-unsupported-explicit.XXXXXX")
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir/package"
set +e
output=$("$KIO_BIN" build wasm --skip-unsupported-targets 2>&1 >/dev/null)
status=$?
set -e
case "$output" in
  *"warning[skipped-unsupported-target]: skipping target"*)
    printf 'unexpected skip warning for an explicit target: %s\n' "$output" >&2
    exit 1
    ;;
esac
if [ "$status" -ne 40 ]; then
  printf 'expected exit 40, got %s\n' "$status" >&2
  exit 1
fi
