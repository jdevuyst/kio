#!/bin/sh
# The full compiler infers the literal type. The Prime diagnostic shows how
# to write that same type explicitly.
set -eu
cd workdir
"$KIO_BIN" check
"$(dirname "$KIO_BIN")/kio-prime" check
