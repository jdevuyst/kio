#!/bin/sh
set -eu
original=$PWD/workdir
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp -R "$original" "$scratch/consumer"
cd "$scratch/consumer"
mkdir -p deps/orig
mv foo deps/orig/foo
sed 's|foo/library.pkg.kio|deps/orig/foo/library.pkg.kio|' "$original/foo.dep.kio" >foo.dep.kio
status=0
"$KIO_BIN" clean dep foo || status=$?
for name in library.pkg.kio src/item.kio; do
  if ! cmp "$original/foo/$name" "deps/orig/foo/$name"; then
    printf 'clean damaged the original %s\n' "$name" >&2
    exit 1
  fi
done
exit "$status"
