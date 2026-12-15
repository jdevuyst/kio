#!/bin/sh
set -eu

"$KIO_BIN" doc check
"$KIO_BIN" doc build --md --html
node check.cjs
