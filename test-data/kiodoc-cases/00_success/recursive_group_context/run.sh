#!/bin/sh
set -eu


"$KIO_BIN" doc build --md
sed -n '/<h3 id="item-pkg-Node"/,$p' out/docs-md/pkg.md | sed 's/<[^>]*>//g; /^[[:space:]]*$/d'
