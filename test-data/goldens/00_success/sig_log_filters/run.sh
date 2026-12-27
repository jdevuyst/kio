#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || { printf 'cannot make scratch dir\n' >&2; exit 1; }
cp -R workdir/app.pkg.kio workdir/src "$scratch/" || exit 1
cd "$scratch" || exit 1

# v(1): nonbreaking export add of `serve`.
"$KIO_BIN" sig stage >/dev/null 2>&1 || exit 1
"$KIO_BIN" sig commit -m "gen 1" >/dev/null 2>&1 || exit 1

# v(2): breaking removal of `serve` + nonbreaking add of `widen`.
printf 'mod api;\n\npub fn widen() -> . { () }\n' > src/api.kio
"$KIO_BIN" sig stage --force >/dev/null 2>&1 || exit 1
"$KIO_BIN" sig commit -m "gen 2" >/dev/null 2>&1 || exit 1

# v(3): nonbreaking add of `extend`.
printf 'mod api;\n\npub fn widen() -> . { () }\n\npub fn extend() -> . { () }\n' > src/api.kio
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
