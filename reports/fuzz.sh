#!/bin/sh
#
# Layer-(3c) fuzz signal for the parser and lexer entry points.
#
# Build coverage-instrumented targets with stable Rust, then run libFuzzer
# directly so a child finding is distinguishable from a failed build.
#
# POSIX sh only.

set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/.." && pwd)

TIMEOUT=180
TARGET=

while [ $# -gt 0 ]; do
  case "$1" in
    --timeout=*) TIMEOUT=${1#--timeout=} ;;
    --timeout)
      shift
      [ $# -gt 0 ] || { printf 'error: --timeout requires a value\n' >&2; exit 2; }
      TIMEOUT=$1
      ;;
    --target=*) TARGET=${1#--target=} ;;
    --target)
      shift
      [ $# -gt 0 ] || { printf 'error: --target requires a value\n' >&2; exit 2; }
      TARGET=$1
      ;;
    -h|--help)
      cat <<EOF
Usage: sh $0 [--target=<name>] [--timeout=<seconds>]

Run libFuzzer (via cargo-fuzz) over the kio-rs parser and lexer
fuzz targets.

--target restricts the run to a single target (parse or lex).
Default runs every target in kio-rs/fuzz/fuzz_targets/.
--timeout is the per-target fuzzing budget (default 180 seconds).
Each input has at most three seconds. A separate watchdog bounds each run
to the budget plus the per-input limit and two seconds of startup grace.
EOF
      exit 0
      ;;
    *) printf 'error: unknown argument: %s\n' "$1" >&2; exit 2 ;;
  esac
  shift
done

case "$TIMEOUT" in ''|*[!0-9]*) printf 'error: --timeout requires positive seconds\n' >&2; exit 2 ;; esac
if ! [ "$TIMEOUT" -gt 0 ] 2>/dev/null; then
  printf 'error: --timeout requires positive seconds\n' >&2
  exit 2
fi

unset RUSTC_BOOTSTRAP
exec sh "$REPO_ROOT/ci/impl-toolchain.sh" toolchain-exec rust,python \
  --environment optional --helpers cargo:cargo-fuzz -- sh -c '
    python_bin=$(command -v python3 || command -v python) || exit 2
    exec "$python_bin" -B "$@"
  ' sh "$SCRIPT_DIR/lib/fuzz_report.py" "$TIMEOUT" "$TARGET"
