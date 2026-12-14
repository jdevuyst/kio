#!/bin/sh
# Exercise the production check in a small repository, including a match
# after a different file with the same name has already been examined.
set -eu
here=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
git init -q
mkdir -p ci/checks/repo-lint test-data/poc/macros/workdir test-data/consumer
cp "$here/golden-reference-deps.sh" ci/checks/repo-lint/
canonical=test-data/poc/macros/workdir
consumer=test-data/consumer
printf 'canonical\n' >"$canonical/derive.kio"
printf 'materialized\n' >"$consumer/match.kio"
printf 'reference\n' >"$canonical/match.kio"
git add test-data
sh ci/checks/repo-lint/golden-reference-deps.sh
cp "$canonical/derive.kio" "$consumer/derive.kio"
git add "$consumer/derive.kio"
status=0
sh ci/checks/repo-lint/golden-reference-deps.sh >log 2>&1 || status=$?
[ "$status" -eq 1 ]
grep -Fxq "  $consumer/derive.kio" log
if ln -s ../poc/macros/workdir/match.kio "$consumer/link.kio" 2>/dev/null &&
    [ -L "$consumer/link.kio" ]; then
  git add "$consumer/link.kio"
  status=0
  sh ci/checks/repo-lint/golden-reference-deps.sh >log 2>&1 || status=$?
  [ "$status" -eq 1 ]
  grep -Fxq "  $consumer/link.kio" log
fi
