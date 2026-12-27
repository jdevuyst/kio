#!/bin/sh
#
# Sourced by interactive shells in the Kio devcontainer image.

_kio_devcontainer_target_help() {
  case $- in
    *i*) ;;
    *) return 0 ;;
  esac

  [ -z "${KIO_DEVCONTAINER_HIDE_TARGET_HELP:-}" ] || return 0
  [ -z "${KIO_DEVCONTAINER_TARGET_HELP_SHOWN:-}" ] || return 0
  export KIO_DEVCONTAINER_TARGET_HELP_SHOWN=1

  cache_root=${XDG_CACHE_HOME:-${HOME:-}/.cache}
  if [ -n "$cache_root" ]; then
    cache_dir=$cache_root/kio
    marker=$cache_dir/devcontainer-target-help-shown
    [ ! -f "$marker" ] || return 0
    if mkdir -p "$cache_dir" 2>/dev/null; then
      : >"$marker" 2>/dev/null || true
    fi
  fi

  checkout=$(git rev-parse --show-toplevel 2>/dev/null) || checkout=
  ci=$checkout/ci/target/debug/kio-ci
  installed=
  available=
  if [ -n "$checkout" ] && [ -x "$ci" ]; then
    installed=$("$ci" toolchain list --format=local-ids 2>/dev/null) || installed=
    available=$("$ci" toolchain list --format=ids 2>/dev/null) || available=
  fi

  printf '\nKio devcontainer: the minimal toolchain is installed. Use --core for Python, Firefox and proof tools.\n'
  if [ -n "$available" ]; then
    printf 'Compatible local host tools: %s\n' "${installed:-check with kio-ci toolchain list}"
    printf 'Available backends: %s\n' "$available"
  else
    printf 'Build the launcher with sh ci/bootstrap.sh and run ci/target/debug/kio-ci toolchain list.\n'
  fi
  printf 'From the repository root, for example:\n'
  printf '  ci/target/debug/kio-ci toolchain install --core\n'
  printf '  ci/target/debug/kio-ci toolchain install go,java\n'
  printf '  ci/target/debug/kio-ci exec --toolchain=go,java -- go version\n'
  printf 'Set KIO_DEVCONTAINER_HIDE_TARGET_HELP=1 to hide this message.\n'
  printf '\n'
}

_kio_devcontainer_target_help
