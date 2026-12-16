#!/bin/sh
set -eu

"$KIO_BIN" doc check
"$KIO_BIN" doc build --format=md --format=html
node check.cjs
