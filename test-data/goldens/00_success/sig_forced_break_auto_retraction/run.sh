#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || { printf 'cannot make scratch dir\n' >&2; exit 1; }
cp -R workdir/app.pkg.kio workdir/src "$scratch/" || exit 1
cd "$scratch" || exit 1

expect_exit() {
  want=$1
  shift
  "$@" >/dev/null 2>&1
  got=$?
  if [ "$got" -ne "$want" ]; then
    # shellcheck disable=SC2016
    printf 'expected exit %s from `%s`, got %s\n' "$want" "$*" "$got" >&2
    exit 1
  fi
}

# Seal v(1) with `pub fn serve`.
expect_exit 0 "$KIO_BIN" sig stage
expect_exit 0 "$KIO_BIN" sig commit
expect_exit 0 "$KIO_BIN" sig status

# Break: drop `serve`; force-record it into the OPEN v(2) draft (do NOT
# seal). Status is 82 (recorded break, pending).
printf 'mod api;\n\npub fn other() -> . { () }\n' > src/api.kio
expect_exit 0 "$KIO_BIN" sig stage --force
expect_exit 82 "$KIO_BIN" sig status
grep -Eq 'v\(2\) \{' app.sig.kio || {
  printf 'the forced break should have opened a v(2) draft block\n' >&2
  cat app.sig.kio >&2
  exit 1
}

# RESTORE the sealed v(1) shape: re-add `pub fn serve`, drop `other`. The
# break no longer exists vs the sealed contract.
printf 'mod api;\n\npub fn serve() -> . { () }\n' > src/api.kio

# Re-stage reconciles the stale draft. The recompute (diff(v(1), live))
# is empty, so the forced break self-retracts.
expect_exit 0 "$KIO_BIN" sig stage

# Status returns to clean.
expect_exit 0 "$KIO_BIN" sig status

# The open draft no longer carries a `v(2)` block — and therefore no
# `breaking { }` section. (The header line `sig app v(2);` is not a
# block; `v(2) {` is.)
if grep -Eq 'v\(2\) \{' app.sig.kio; then
  printf 'the open draft must no longer carry a v(2) breaking block after retraction\n' >&2
  cat app.sig.kio >&2
  exit 1
fi
