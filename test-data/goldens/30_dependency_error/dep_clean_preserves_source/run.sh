#!/bin/sh
# A dependency declares its own original package inside the tree it would clean.
set -eu
original=$PWD/workdir
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cp -R "$original" "$scratch/consumer"
cd "$scratch/consumer"
status=0
"$KIO_BIN" dep clean foo || status=$?
for name in library.pkg.kio item.kio; do
  if ! cmp "$original/foo/$name" "foo/$name"; then
    printf 'clean damaged the original %s\n' "$name" >&2
    exit 1
  fi
done
exit "$status"
