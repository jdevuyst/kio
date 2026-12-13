#!/bin/sh

# Exercise the abort handler without launching the full gate or delivering signals.
set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
scratch_parent=${TMPDIR:-"$REPO_ROOT/target"}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "$scratch_parent/ci-all-cancellation-selftest.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

fail() {
  printf 'ci-all-cancellation-selftest: %s\n' "$*" >&2
  exit 1
}

[ "$(grep -c '^on_exit() {$' "$REPO_ROOT/ci/all.sh")" -eq 1 ] ||
  fail 'expected exactly one abort handler'
awk '
  /^on_exit\(\) \{$/ { copying=1 }
  copying { print }
  copying && /^}$/ { complete=1; exit }
  END { if (!complete) exit 1 }
' "$REPO_ROOT/ci/all.sh" >"$scratch/on-exit.sh" ||
  fail 'cannot extract the complete abort handler'

mkdir -p "$scratch/records/logs"
# A stale file in the log directory must never be used as a signal target.
printf '1234\n' >"$scratch/records/logs/previous.pgid"

# Intercept shell builtins. If a worker has not yet entered its supervisor,
# waiting for the whole set of wrappers keeps its cancellation request alive.
sh -c '
  set -eu
  TMPDIR_LOGS=$1
  cleanup_source=$2
  kill() { printf "signal %s\\n" "$*"; }
  wait() {
    [ "$#" -eq 0 ] && [ -f "$TMPDIR_LOGS/cancel" ] || exit 91
    printf "drained\\n"
  }
  rm() { :; }
  emit_done() { printf "DONE %s\\n" "$1"; }
  done_status=
  KEEP_LOGS=1
  PROG=ci-all-cancellation-selftest
  . "$cleanup_source"
  set +e
  (exit 143)
  on_exit
' sh "$scratch/records" "$scratch/on-exit.sh" >"$scratch/cleanup.log" 2>&1 ||
  fail 'abort handler failed'
printf 'drained\nDONE aborted (exit 143)\n' >"$scratch/expected"
head -n 2 "$scratch/cleanup.log" >"$scratch/observed"
if ! cmp -s "$scratch/expected" "$scratch/observed" ||
   grep -q '^signal ' "$scratch/cleanup.log"; then
  cat "$scratch/cleanup.log" >&2
  fail 'expected cancellation and drain before the terminal verdict, with no worker signals from logs'
fi

printf 'ci-all-cancellation-selftest: ok (cancel before wait, drain before verdict)\n'
