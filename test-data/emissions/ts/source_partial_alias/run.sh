#!/bin/sh
# SUBJECT: A checked partial host constructor remains usable as an explicit higher-kinded alias argument.
# CONTRACT: specs/backends/ts.md § Higher-kinded types.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd "$scratch/host"; tsc --strict --target es2020 --module nodenext --moduleResolution nodenext --outDir "$scratch/compiled" consumer.mts)
node "$scratch/compiled/consumer.mjs"
