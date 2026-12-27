#!/bin/sh
#
# Build the `kio` binary the editor's language server runs.
#
# `devcontainer.json` points $KIO_BIN at `kio-rs/target/debug/kio`, and the
# vscode-kio extension resolves its server as `kio.server.path` → $KIO_BIN →
# $PATH — so that file, and not whatever $PATH happens to find, is what
# serves `kio lsp`. Keeping it current is this script's whole job.
#
# Pulling new sources leaves the ignored target directory in place.
# Ask Cargo on every attach so it can refresh a stale language server
# and reuse the binary when its inputs are unchanged.
#
# Debug, not release: a debug rebuild after a pull costs seconds where a
# release rebuild costs minutes, and that cost lands on every attach — while
# for analysing a single package the debug binary is fast enough. A
# developer who wants a release server points `kio.server.path` at one.
#
# POSIX sh only.

set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/.." && pwd)

cd "$REPO_ROOT"

if [ ! -f kio-rs/Cargo.toml ]; then
  echo "refresh-kio: no kio-rs/Cargo.toml; skipping"
  exit 0
fi

echo "refresh-kio: cargo build --bin kio (the language server's binary)"
# The lifecycle test already holds a work permit. Reuse its launcher
# so the hook never tries to bootstrap a scheduler inside that permit.
ci=${KIO_DEVCONTAINER_CI:-}
if [ -z "$ci" ]; then
  ci=$(sh ci/bootstrap.sh)
fi
toolchain_exports=$("$ci" toolchain env --minimal --format=sh) || {
  status=$?
  if [ -z "${KIO_DEVCONTAINER_CI:-}" ]; then
    printf '%s\n' 'If the toolchain pins changed, run sh .devcontainer/update-content.sh from the repository root and reconnect.' >&2
  fi
  exit "$status"
}
eval "$toolchain_exports"
( cd kio-rs && "$ci" exec cargo build --bin kio )
