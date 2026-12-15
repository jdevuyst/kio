#!/bin/sh
set -eu
cd workdir || exit

printf '%s\n' \
  ':pure () // trailing comment' \
  ':pure (); () } fn injected() { emit("seen")' \
  ':quit' |
  "$KIO_BIN" repl demo/main
