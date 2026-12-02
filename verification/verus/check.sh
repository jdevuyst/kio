#!/bin/sh
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
VERUS=${VERUS:-verus}
export VERUS
version=$("$VERUS" --version | awk '$1 == "Version:" {print $2}')
expected=$(cat "$here/verus-version")
if [ "$version" != "$expected" ]; then
  printf 'Verus %s required, found %s\n' "$expected" "$version" >&2
  exit 1
fi
for subject in "$here"/*/; do
  sh "${subject}check.sh"
done
