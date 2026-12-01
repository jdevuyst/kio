#!/bin/sh
# The suggested rename must leave the reference to the outer binding intact.
set -eu
cd workdir
"$KIO_BIN" test
