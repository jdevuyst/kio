#!/bin/sh
# `kio sig log` display filters: `--breaking` shows only versions with a
# breaking section (and only their breaking entries); `--since N` shows
# only versions after N; the two combine. This case builds a
# three-version changelog with mixed breaking / nonbreaking content and
# asserts each filter scopes correctly.
#
# The flow *mutates* the package, so it runs in a private scratch copy of
# `workdir` rather than in `workdir` itself.
#
# Changelog messages are kept generic ("gen N") so the item-name
# assertions match the declarations themselves, not a message mention.
set -u

scratch=$(mktemp -d) || { printf 'cannot make scratch dir\n' >&2; exit 1; }
trap 'rm -rf "$scratch"' EXIT
cp workdir/app.pkg.kio workdir/api.kio "$scratch/" || exit 1
cd "$scratch" || exit 1

# v(1): nonbreaking export add of `serve`.
"$KIO_BIN" sig stage >/dev/null 2>&1 || exit 1
"$KIO_BIN" sig commit -m "gen 1" >/dev/null 2>&1 || exit 1

# v(2): breaking removal of `serve` + nonbreaking add of `widen`.
printf 'mod api;\n\npub fn widen() -> . { () }\n' > api.kio
"$KIO_BIN" sig stage --force >/dev/null 2>&1 || exit 1
"$KIO_BIN" sig commit -m "gen 2" >/dev/null 2>&1 || exit 1

# v(3): nonbreaking add of `extend`.
printf 'mod api;\n\npub fn widen() -> . { () }\n\npub fn extend() -> . { () }\n' > api.kio
"$KIO_BIN" sig stage >/dev/null 2>&1 || exit 1
"$KIO_BIN" sig commit -m "gen 3" >/dev/null 2>&1 || exit 1

# Compare entries from the same successful query.
log_has() {
  grep -Fq "$1" filtered.log || {
    printf 'expected signature log to contain %s\n' "$1" >&2
    cat filtered.log >&2
    exit 1
  }
}
log_lacks() {
  if grep -Fq "$1" filtered.log; then
    printf 'unexpected signature log entry: %s\n' "$1" >&2
    cat filtered.log >&2
    exit 1
  fi
}

"$KIO_BIN" sig log --breaking >filtered.log || exit 1
log_has serve
log_lacks widen
log_lacks extend
log_lacks 'gen 1'
log_lacks 'gen 3'
log_has 'gen 2'

"$KIO_BIN" sig log --breaking --since 1 >filtered.log || exit 1
log_has serve
log_lacks extend

"$KIO_BIN" sig log --since 2 >filtered.log || exit 1
log_has extend
log_lacks serve
log_lacks 'gen 2'

"$KIO_BIN" sig log --breaking --since 2 >filtered.log || exit 1
log_lacks serve

"$KIO_BIN" sig log >filtered.log || exit 1
log_has serve
log_has widen
log_has extend
