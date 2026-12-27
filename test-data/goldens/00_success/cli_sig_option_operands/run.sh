#!/bin/sh
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")
cp -R workdir/*.kio workdir/src "$scratch/"
cd "$scratch"

"$KIO_BIN" --no-cache sig stage --no-cache > /dev/null
"$KIO_BIN" sig commit -m '--help' --message '-h' -m '--no-cache' -m '--force' --no-cache > /dev/null
test "$(sed -n '1p' app.sig.kio)" = 'sig app v(2);'
test ! -e out/.kio-cache
messages=$(sed -n '/^\/\/\/ /p' app.sig.kio)
expected='/// --help
/// -h
/// --no-cache
/// --force'
if [ "$messages" != "$expected" ]; then
  printf '%s\n' 'signature commit did not record its literal message operands' >&2
  exit 1
fi

require_usage_error() {
  status=0
  "$KIO_BIN" sig "$@" > /dev/null 2> diagnostic || status=$?
  test "$status" = 2
  grep -qiE 'requires a|must be a non-negative integer' diagnostic
}
require_usage_error commit -m
require_usage_error commit --message
require_usage_error log --since
require_usage_error log --since --help
require_usage_error log --since --no-cache
"$KIO_BIN" sig --help | grep -q '^Usage:'
