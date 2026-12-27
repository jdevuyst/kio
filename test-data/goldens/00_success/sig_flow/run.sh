#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || { printf 'cannot make scratch dir\n' >&2; exit 1; }
cp -R workdir/app.pkg.kio workdir/src "$scratch/" || exit 1
cd "$scratch" || exit 1

# Assert that `$@` exits with the expected status (first arg).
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

# Fresh package: the export `api.serve` is an unrecorded compatible
# addition against the empty sealed baseline (no host items here, so no
# breaking env adds) — status 81 (stale-but-compatible).
expect_exit 81 "$KIO_BIN" sig status

# Record the compatible delta into the draft (no --force needed).
expect_exit 0 "$KIO_BIN" sig stage

# After recording, the draft matches the live surface; nothing is sealed
# yet and there is no recorded break — status 0 (clean: a compatible
# recorded delta is not pending).
expect_exit 0 "$KIO_BIN" sig status

# Seal v(1) -> open v(2).
expect_exit 0 "$KIO_BIN" sig commit
expect_exit 0 "$KIO_BIN" sig status

# Introduce a breaking change: remove the sealed export `serve`.
printf 'mod api;\n\npub fn other() -> . { () }\n' > src/api.kio

# The break is unrecorded -> status 80 (incompatibility).
expect_exit 80 "$KIO_BIN" sig status

# `kio sig stage` refuses to record a break (exit 40, build-error tier).
expect_exit 40 "$KIO_BIN" sig stage

# `--force` records the break into the draft.
expect_exit 0 "$KIO_BIN" sig stage --force

# Now the break IS recorded but not sealed -> status 82
# (unsealed-break-pending).
expect_exit 82 "$KIO_BIN" sig status

# `commit` seals the recorded break; status returns to clean.
expect_exit 0 "$KIO_BIN" sig commit
expect_exit 0 "$KIO_BIN" sig status

# `kio sig log` pretty-prints the changelog and exits 0.
expect_exit 0 "$KIO_BIN" sig log

# The changelog now records the v(2) breaking removal of `serve`.
"$KIO_BIN" sig log | grep -q 'serve' || {
  # shellcheck disable=SC2016
  printf 'changelog should still record the removed export `serve`\n' >&2
  exit 1
}
