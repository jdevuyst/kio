#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

long=$("$KIO_BIN" --version) || fail "kio --version: non-zero exit"
short=$("$KIO_BIN" -V) || fail "kio -V: non-zero exit"

[ "$long" = "$short" ] \
  || fail "kio -V and --version disagree: '$short' vs '$long'"

# Shape: `kio <major>.<minor>.<patch>`, optionally followed by a
# `-dev (<commit>)` provenance marker for a build ahead of its release tag.
printf '%s\n' "$long" | grep -Eq '^kio [0-9]+\.[0-9]+\.[0-9]+' \
  || fail "kio --version: line is not 'kio <version>…' (got: '$long')"

# The flag is advertised under the top-level help's Options block.
"$KIO_BIN" --help | grep -q -- '--version' \
  || fail "kio --help: '--version' missing from Options"
