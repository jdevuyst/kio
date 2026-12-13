#!/bin/sh
set -eu
version=$("$KIO_BIN" --version)
command=${version%% *}
stage="$command sig stage [--force] [--stdout] [<package-path>...]"
help=$("$KIO_BIN" sig --help)
synopsis=$(printf '%s\n' "$help" | sed -n '1p')
if [ "$synopsis" != "Usage: $command sig [<package-path>...]" ]; then
  printf '%s\n' "signature help must use the active command, got: $synopsis" >&2
  exit 1
fi
if ! printf '%s\n' "$help" | grep -qFx "       $stage"; then
  printf '%s\n' 'signature stage help must show that force and stdout are independent options' >&2
  exit 1
fi
stage_help=$("$KIO_BIN" sig stage --help)
synopsis=$(printf '%s\n' "$stage_help" | sed -n '1p')
if [ "$synopsis" != "Usage: $stage" ]; then
  printf '%s\n' "signature stage help must start with its own usage, got: $synopsis" >&2
  exit 1
fi
