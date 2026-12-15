#!/bin/sh
set -eu
cd workdir || exit
printf '%s\n' ':ls' ':scope' ':quit' | "$KIO_BIN" repl demo
