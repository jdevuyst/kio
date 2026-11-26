#!/bin/sh
# SUBJECT: A module made public by a named row retains its selector when a later function collides.
# CONTRACT: specs/backends/js.md § Named product aliases.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.js-named-row-history.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs"
