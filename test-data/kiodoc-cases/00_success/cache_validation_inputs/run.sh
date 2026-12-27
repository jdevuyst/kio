#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp -R src guide.pkg.kio variant.md harness.md "$scratch/"
cd "$scratch"

failed=0
check() {
  label=$1
  expected=$2
  shift 2
  actual=0
  "$KIO_BIN" "$@" >"$label.stdout" 2>"$label.stderr" || actual=$?
  if [ "$actual" -ne "$expected" ]; then
    printf '%s: expected exit %s, got %s\n' "$label" "$expected" "$actual" >&2
    failed=1
  fi
}

check original 0 doc check

sed 's/variant=package/variant=dependency/' variant.md >changed
mv changed variant.md
check variant-cold 70 --no-cache doc check variant.md
check variant-warm 70 doc check variant.md

sed 's/placeholder="INSERT_HERE"/placeholder="INSERT"/' harness.md >changed
mv changed harness.md
check marker-cold 70 --no-cache doc check harness.md
check marker-warm 70 doc check harness.md

cp guide.pkg.kio original-manifest
printf '\nbridge { missing; }\n' >>guide.pkg.kio
check manifest-cold 70 --no-cache doc check src/guide/topic.kio
check manifest-warm 70 doc check src/guide/topic.kio
mv original-manifest guide.pkg.kio

# The second rejection must still explain the type error, alongside the assembled source.
sed 's/identity(())/identity(identity)/' src/guide/topic.kio >changed
mv changed src/guide/topic.kio
check first-rejection 70 doc check src/guide/topic.kio
check repeated-rejection 70 doc check src/guide/topic.kio
for label in first-rejection repeated-rejection; do
  sed -n 's/^.*: error\[type-error\]: \(..*\)$/\1/p' "$label.stderr" >"$label.reason"
done
if [ ! -s first-rejection.reason ] || ! cmp -s first-rejection.reason repeated-rejection.reason; then
  printf 'cold and warm doc-comment checks must report the compiler reason\n' >&2
  failed=1
fi

exit "$failed"
