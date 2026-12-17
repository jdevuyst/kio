#!/bin/sh
# Run the proof suites and compare the Lean model with both Kio front ends.
set -eu

usage() {
  echo 'usage: verification/check.sh [--compilers /path/to/kio /path/to/kio-prime]' >&2
  exit 2
}
if [ "$#" -ne 0 ]; then
  if [ "$#" -ne 3 ] || [ "$1" != --compilers ]; then usage; fi
  shift
  for bin do
    case "$bin" in /*) ;; *) usage ;; esac
    if [ ! -f "$bin" ] || [ ! -x "$bin" ]; then usage; fi
  done
  [ "$1" != "$2" ] || usage
fi
REPO_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
TMPDIR=${TMPDIR:-${RUNNER_TEMP:-"$REPO_ROOT/target"}}
mkdir -p "$TMPDIR"
TMPDIR=$(CDPATH='' cd -- "$TMPDIR" && pwd)
export TMPDIR
work=$(mktemp -d "$TMPDIR/kio-proofs.XXXXXX")
trap 'rm -rf "$work"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

# The caller supplies the tools. Scope Lean's bundled compiler and linker
# to the Lean checks so standalone Cargo builds use the host toolchain.
lean_path=$PATH
if [ -n "${KIO_LEAN:-}" ]; then
  lean_path=$(dirname -- "$KIO_LEAN"):$PATH
fi
export RUSTUP_AUTO_INSTALL=0
for program in lean "${VERUS:-verus}"; do
  if ! PATH="$lean_path" command -v "$program" >/dev/null; then
    printf 'Missing %s. See verification/README.md for proof tool setup.\n' "$program" >&2
    exit 1
  fi
done

cd "$REPO_ROOT"
if [ "$#" -eq 2 ]; then
  KIO=$1
  KIO_PRIME=$2
else
  # Standalone runs need only the compiler workspace and proof tools.
  build() (
    cd "$REPO_ROOT/kio-rs"
    target=target/kio-corpus-tools/$1
    name=$2
    shift 2
    cargo build --locked --target-dir "$target" \
      --config profile.dev.package.kio-lang.opt-level=2 \
      --config profile.dev.package.kio-lang.debug-assertions=true \
      --config profile.dev.package.kio-lang.overflow-checks=true \
      --config profile.dev.package.blake3.opt-level=2 "$@"
    cp "$target/debug/$name" "$work/$name"
  )
  build kio-lsp-cli kio --all-features --bins
  build kio-prime kio-prime --no-default-features --features prime,cli,parallel --bin kio-prime
  KIO=$work/kio
  KIO_PRIME=$work/kio-prime
fi
export KIO KIO_PRIME
PATH="$lean_path" sh verification/lean/check.sh
PATH="$lean_path" python3 -B verification/lean/check_import_cache.py
sh verification/verus/check.sh
