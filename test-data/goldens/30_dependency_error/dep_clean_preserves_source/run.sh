#!/bin/sh
set -eu
original=$PWD/workdir
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp -R "$original" "$scratch/consumer"
cd "$scratch/consumer"
status=0
"$KIO_BIN" clean dep foo || status=$?
for name in library.pkg.kio item.kio; do
  if ! cmp "$original/foo/$name" "foo/$name"; then
    printf 'clean damaged the original %s\n' "$name" >&2
    exit 1
  fi
done
exit "$status"
