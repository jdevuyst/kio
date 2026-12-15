#!/bin/sh
set -eu
cd workdir || exit
printf '%s\n' \
  ':t ((), (), ())' \
  ':t (((), ()), ())' \
  ':t .(x: . | ! | .) { x }' \
  ':t .(x: (. | !) | .) { x }' \
  ':t .(x: . & (! | .)) { x }' \
  ':quit' | "$KIO_BIN" repl display
