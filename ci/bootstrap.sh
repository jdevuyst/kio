#!/bin/sh
# Enter the checkout on a machine that may not have Rust yet.
set -eu

case "$#:${1-}" in
  0:) ;;
  1:--help|1:-h)
    cat <<'EOF'
Usage: sh ci/bootstrap.sh

Build this checkout's kio-ci with the pinned Rust toolchain. Install
that toolchain if needed. The first build may download dependencies.
On a terminal, choose development tools or press Enter to finish.
In scripts, print next steps on stderr and the executable path on stdout.
KIO_TOOLCHAINS_ROOT overrides the shared store with an absolute directory.
EOF
    exit 0 ;;
  *) printf 'Usage: sh ci/bootstrap.sh\n' >&2; exit 2 ;;
esac

fail() { printf 'bootstrap: %s\n' "$*" >&2; exit 2; }
repo=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd -P)
cd "$repo"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) suffix=.exe ;;
  Linux|Darwin) suffix= ;;
  *) fail 'expected Linux, macOS or Git for Windows' ;;
esac

# Git lists the primary worktree first. Do not derive the store by
# stripping .git: a checkout may use a separate Git directory.
if [ -z "${KIO_TOOLCHAINS_ROOT:-}" ]; then
  primary=$repo
  if [ -e .git ]; then
    trees=$(git -c core.quotePath=false worktree list --porcelain) ||
      fail 'cannot list worktrees; set KIO_TOOLCHAINS_ROOT'
    first=$(printf '%s\n' "$trees" | sed -n '1s/^worktree //p')
    case "$first" in /*|[A-Za-z]:/*) ;; *) fail 'set KIO_TOOLCHAINS_ROOT for this checkout' ;; esac
    [ -e "$first/.git" ] || fail 'primary checkout unavailable; set KIO_TOOLCHAINS_ROOT'
    primary=$first
  fi
  KIO_TOOLCHAINS_ROOT=$primary/.toolchains
fi
case "$KIO_TOOLCHAINS_ROOT" in
  /*) ;;
  [A-Za-z]:/*|[A-Za-z]:\\*)
    [ -n "$suffix" ] || fail 'KIO_TOOLCHAINS_ROOT must be absolute'
    KIO_TOOLCHAINS_ROOT=$(cygpath -u "$KIO_TOOLCHAINS_ROOT") ;;
  *) fail 'KIO_TOOLCHAINS_ROOT must be absolute' ;;
esac
if [ -d "$KIO_TOOLCHAINS_ROOT" ]; then
  resolved=$(CDPATH='' cd -- "$KIO_TOOLCHAINS_ROOT" && pwd -P)
  [ "$resolved" != / ] || fail 'a filesystem root cannot be a toolchain store'
  if [ -n "$suffix" ]; then
    drive=$(cygpath -m "$resolved")
    case "$drive" in [A-Za-z]:/|[A-Za-z]:) fail 'a drive root cannot be a toolchain store' ;; esac
  fi
else
  case "/$KIO_TOOLCHAINS_ROOT/" in */../*) fail 'use an absolute store path without ..' ;; esac
fi
export KIO_TOOLCHAINS_ROOT

# Resolve just enough Rust to build the launcher. Full development tools
# and helper programs are installed by kio-ci after this step.
case "$(uname -s):$(uname -m)" in
  Darwin:arm64) platform=macos-arm64 ;;
  Darwin:x86_64) platform=macos-x64 ;;
  Linux:x86_64) platform=linux-x64 ;;
  Linux:aarch64|Linux:arm64) platform=linux-arm64 ;;
  MINGW*:x86_64|MSYS*:x86_64|CYGWIN*:x86_64) platform=windows-x64 ;;
  *) fail 'no pinned Rust toolchain for this host' ;;
esac
rust=$(sed -n 's/^rust = { version = "\([0-9.]*\)".*/\1/p' .mise/config.toml)
manifest=tools/toolchains/rustup.toml
pin() {
  awk -F '"' -v section="$1" -v field="$2" '
    /^\[/ { current=$0 }
    current == section && index($0, field " = \"") == 1 { print $2; count++ }
    END { if (count != 1) exit 1 }
  ' "$manifest"
}
version=$(pin '' version) || fail 'invalid Rustup pin'
triple=$(pin "[platform.$platform]" triple) || fail 'missing Rust host'
expected=$(pin "[platform.$platform]" sha256) || fail 'missing Rustup checksum'
[ -n "$rust" ] || fail 'invalid Rust pin'
[ "${#expected}" -eq 64 ] || fail 'invalid Rustup checksum length'

export RUSTUP_HOME="$KIO_TOOLCHAINS_ROOT/rustup"
manager=$KIO_TOOLCHAINS_ROOT/cargo-manager
rustup=$manager/bin/rustup$suffix
bin=$RUSTUP_HOME/toolchains/$rust-$triple/bin
verify() {
  if command -v sha256sum >/dev/null 2>&1; then
    digest=$(sha256sum <"$1")
  else
    digest=$(shasum -a 256 <"$1")
  fi
  [ "${digest%% *}" = "$expected" ] || fail "Rustup checksum mismatch: $1"
}

# Use the same directory lock as the native installer. The build itself
# can take minutes and uses Cargo's own lock.
(
  lock=$KIO_TOOLCHAINS_ROOT/setup.lock
  mkdir -p "$KIO_TOOLCHAINS_ROOT"
  mkdir "$lock" || fail "cannot lock $lock; check for a running installation"
  init=$lock/rustup-init$suffix
  trap 'rm -f "$init" "$lock/pid"; rmdir "$lock"' EXIT
  trap 'exit 1' HUP INT TERM
  echo "$$" >"$lock/pid"
  for dir in "$manager" "$manager/bin" "$RUSTUP_HOME"; do
    [ ! -L "$dir" ] || fail "refusing linked tool directory: $dir"
  done
  export CARGO_HOME="$manager"
  if [ ! -e "$rustup" ]; then
    printf 'bootstrap: installing Rustup %s\n' "$version"
    curl --fail --location --silent --show-error --retry 2 \
      "https://static.rust-lang.org/rustup/archive/$version/$triple/rustup-init$suffix" >"$init"
    verify "$init"
    chmod +x "$init"
    "$init" -y --no-modify-path --default-toolchain none --profile minimal
  fi
  verify "$rustup"
  if [ ! -x "$bin/rustc$suffix" ] || [ ! -x "$bin/cargo$suffix" ]; then
    "$rustup" toolchain install "$rust" --profile minimal --no-self-update
  fi
) >&2
export PATH="$bin:$PATH" RUSTC="$bin/rustc$suffix" RUSTDOC="$bin/rustdoc$suffix"
case "$("$RUSTC" --version)" in
  "rustc $rust "*) ;;
  *) fail "expected Rust $rust in $bin" ;;
esac
"$bin/cargo$suffix" build --locked --manifest-path ci/Cargo.toml \
  --bin kio-ci --target-dir "$repo/ci/target" >&2
binary=$repo/ci/target/debug/kio-ci$suffix
[ -x "$binary" ] || fail "missing executable after build: $binary"
"$binary" toolchain setup
printf '%s\n' "$binary"
