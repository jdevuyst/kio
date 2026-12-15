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

tools=${KIO_TOOLCHAINS_ROOT:-"$REPO_ROOT/.toolchains"}
store=$tools/verification
lean_version=$(sed -n 's|^leanprover/lean4:v||p' "$REPO_ROOT/verification/lean/lean-toolchain")
verus_version=$(cat "$REPO_ROOT/verification/verus/verus-version")

# Only cold provisioning uses these Linux distribution/utility formats. Hold
# the lock through atomic publication so concurrent worktrees download once.
provision() (
  archive=$1 url=$2 unpacked=$3 destination=$4
  if [ "$(uname -s)/$(uname -m)" != Linux/x86_64 ]; then
    printf 'Install the pinned %s on this platform. Automatic downloads use x86-64 Linux archives.\n' "$5" >&2
    exit 1
  fi
  mkdir -p "$store"
  exec 9>"$destination.lock"
  flock 9
  [ ! -d "$destination" ] || exit 0
  expected=$(awk -v asset="$archive" '$2 == asset {print $1}' "$REPO_ROOT/verification/proofs-linux.sha256")
  [ -n "$expected" ] || { printf 'Missing checksum for %s\n' "$archive" >&2; exit 1; }
  curl --fail --location --silent --show-error --retry 2 -o "$work/$archive" "$url"
  (cd "$work" && printf '%s  %s\n' "$expected" "$archive" | sha256sum --check -)
  stage=$(mktemp -d "$store/.unpack.XXXXXX")
  trap 'rm -rf "$stage"' EXIT
  case "$archive" in
    *.tar.zst) tar --zstd -xf "$work/$archive" -C "$stage" ;;
    *.zip)
      python3 - "$work/$archive" "$stage" <<'PY'
from pathlib import Path
import sys
import zipfile

with zipfile.ZipFile(sys.argv[1]) as archive:
    for member in archive.infolist():
        path = Path(archive.extract(member, sys.argv[2]))
        execute_bits = (member.external_attr >> 16) & 0o111
        if execute_bits:
            path.chmod(path.stat().st_mode | execute_bits)
PY
      ;;
  esac
  mv "$stage/$unpacked" "$destination"
  rm "$work/$archive"
)

lean_matches() (
  cd "$REPO_ROOT/verification/lean" || return 1
  version=$(PATH="$lean_path" lean --version 2>/dev/null) || return 1
  prefix=$(PATH="$lean_path" lean --print-prefix 2>/dev/null) || return 1
  [ -x "$prefix/bin/lake" ] || return 1
  case "$version" in "Lean (version $lean_version,"*) return 0 ;; *) return 1 ;; esac
)
lean_path=$PATH
if ! lean_matches; then
  lean_dist=lean-$lean_version-linux
  provision "$lean_dist.tar.zst" "https://github.com/leanprover/lean4/releases/download/v$lean_version/$lean_dist.tar.zst" \
    "$lean_dist" "$store/$lean_dist" "Lean $lean_version"
  lean_path="$store/$lean_dist/bin:$PATH"
  lean_matches || { printf 'Expected Lean %s in %s\n' "$lean_version" "$store/$lean_dist" >&2; exit 1; }
fi

# Keep the release's Rust selection local to Verus. Kio's compiler builds use
# the repository environment.
verus_env() (
  if [ -x "$tools/cargo-manager/bin/rustup" ]; then
    PATH="$tools/cargo-manager/bin:$PATH"
    RUSTUP_HOME=$tools/rustup
    export PATH RUSTUP_HOME
  fi
  "$@"
)
verus_matches() {
  version=$(verus_env "$1" --version 2>/dev/null) || return 1
  [ "$(printf '%s\n' "$version" | awk '$1 == "Version:" {print $2}')" = "$verus_version" ]
}
# The official launcher itself needs its matching Rust even for --version.
# Read the installed distribution metadata when that Rust is absent.
release_rust() {
  python3 - "$1" "$verus_version" <<'PY'
import json
from pathlib import Path
import sys

metadata = Path(sys.argv[1]).resolve().with_name("version.json")
if metadata.is_file():
    release = json.loads(metadata.read_text())["verus"]
    if release["version"] == sys.argv[2]:
        print(release["toolchain"])
PY
}
requested=${VERUS:-}
verifier=$(command -v "${requested:-verus}" || :)
case "$verifier" in /*|'') ;; *) verifier="$(pwd)/$verifier" ;; esac
if [ -z "$verifier" ] || ! verus_matches "$verifier"; then
  rust=''
  if [ -n "$verifier" ]; then rust=$(release_rust "$verifier"); fi
  if [ -z "$rust" ]; then
    if [ -n "$requested" ]; then
      printf 'VERUS=%s must select Verus %s\n' "$requested" "$verus_version" >&2
      exit 1
    fi
    verus_dist=verus-$verus_version-x86-linux
    provision "$verus_dist.zip" "https://github.com/verus-lang/verus/releases/download/release/$verus_version/$verus_dist.zip" \
      verus-x86-linux "$store/$verus_dist" "Verus $verus_version"
    verifier=$store/$verus_dist/verus
    rust=$(release_rust "$verifier")
    [ -n "$rust" ] || { printf 'Expected Verus %s in %s\n' "$verus_version" "$store/$verus_dist" >&2; exit 1; }
  fi
  if ! verus_env rustup run "$rust" rustc --version >/dev/null 2>&1; then
    verus_env rustup toolchain install "$rust" --profile minimal --no-self-update
  fi
  verus_matches "$verifier" || { printf 'Could not run Verus %s with Rust %s\n' "$verus_version" "$rust" >&2; exit 1; }
fi
VERUS=$verifier
export VERUS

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
PATH="$lean_path" python3 verification/lean/check_import_cache.py
verus_env sh verification/verus/check.sh
