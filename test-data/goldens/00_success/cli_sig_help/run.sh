#!/bin/sh
set -eu
version=$("$KIO_BIN" --version)
command=${version%% *}
help=$("$KIO_BIN" sig stage --help)
synopsis=$(printf '%s\n' "$help" | sed -n '1p')
if [ "$synopsis" != "Usage: $command sig [<package-path>...]" ]; then
  printf '%s\n' "signature help must use the active command, got: $synopsis" >&2
  exit 1
fi
if ! printf '%s\n' "$help" | grep -qFx "       $command sig stage [--force] [--stdout] [<package-path>...]"; then
  printf '%s\n' 'signature stage help must show that force and stdout are independent options' >&2
  exit 1
fi
