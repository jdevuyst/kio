#!/bin/sh
# SUBJECT: Typed named product aliases share exact canonical representations through generic boundaries.
# CONTRACT: specs/backends/ts.md § Named product aliases.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
"${KIO_CASE_TOOL:?}" inspect ts-named-product-representations out/ts/named_rows.d.ts
(cd "$scratch/host"; tsc --strict --target es2020 --module nodenext --moduleResolution nodenext --outDir "$scratch/compiled" check.mts)
node "$scratch/compiled/check.mjs"
