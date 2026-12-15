#!/bin/sh
# SUBJECT: A module made public by a named row retains its selector when a later function collides.
# CONTRACT: specs/backends/js.md § Named product aliases.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs"
