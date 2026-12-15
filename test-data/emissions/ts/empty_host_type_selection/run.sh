#!/bin/sh
# SUBJECT: selecting an uninhabited host constructor fails even though a type lambda may explicitly return never.
# CONTRACT: specs/backends/ts.md § Host record contract.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch/host"
tsc --strict --noEmit --target es2020 --module nodenext --moduleResolution nodenext check.ts
