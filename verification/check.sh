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
  (
    cd "$REPO_ROOT/kio-rs"
    target=target/kio-corpus-tools/compilers
    features=$(python3 -c '
import json, os, subprocess
metadata = subprocess.check_output([
    "cargo", "metadata", "--locked", "--no-deps", "--format-version=1",
    "--manifest-path", "dist/Cargo.toml",
])
dist, = json.loads(metadata)["packages"]
dep, = [d for d in dist["dependencies"] if d["name"] == "kio-lang" and d["kind"] is None]
features = dep["features"]
if (dep["uses_default_features"] or not features or not os.path.samefile(dep["path"], ".")
        or {"prime", "default"}.intersection(features)):
    raise SystemExit("Expected explicit distribution features without prime or default")
print(",".join(features + ["prime"]))')
    cargo build --locked --target-dir "$target" --no-default-features \
      --features "$features" --bin kio --bin kio-prime --message-format=json-render-diagnostics \
      --config profile.dev.package.kio-lang.opt-level=2 \
      --config profile.dev.package.kio-lang.debug-assertions=true \
      --config profile.dev.package.kio-lang.overflow-checks=true \
      --config profile.dev.package.blake3.opt-level=2 >"$work/build.jsonl"
    # Cargo can redirect its output to a target-specific subdirectory.
    python3 - "$work" <<'PY'
import json, os, shutil, sys
work = sys.argv[1]
with open(os.path.join(work, "build.jsonl")) as stream:
    artifacts = [a for a in map(json.loads, stream)
                 if a["reason"] == "compiler-artifact" and a["executable"]
                 and a["target"]["kind"] == ["bin"]
                 and os.path.samefile(a["manifest_path"], "Cargo.toml")]
if (sorted(a["target"]["name"] for a in artifacts) != ["kio", "kio-prime"]
        or len({a["package_id"] for a in artifacts}) != 1):
    raise SystemExit("Expected kio and kio-prime from one build of kio-lang")
for a in artifacts:
    shutil.copy(a["executable"], os.path.join(work, a["target"]["name"]))
PY
  )
  KIO=$work/kio
  KIO_PRIME=$work/kio-prime
fi
export KIO KIO_PRIME
PATH="$lean_path" sh verification/lean/check.sh
sh verification/verus/check.sh
