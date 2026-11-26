#!/bin/sh
# SUBJECT: Named product alias adapters construct and inspect canonical rows via public members.
# CONTRACT: specs/backends/js.md § Named product aliases.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.js-named-rows.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
node "$scratch/host/check.mjs"
