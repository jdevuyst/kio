#!/bin/sh
# SUBJECT: Named product alias adapters construct and inspect canonical rows via public members.
# CONTRACT: specs/backends/js.md § Named product aliases.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs"
