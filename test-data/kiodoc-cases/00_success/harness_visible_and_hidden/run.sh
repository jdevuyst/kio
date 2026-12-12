#!/bin/sh
# Each document supplies its own harness named main.
set -eu
"$KIO_BIN" doc check visible.md hidden.md
