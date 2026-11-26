#!/bin/sh
# SUBJECT: Sealed Rust callback modules and specialization aliases survive a later source-name collision.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp -R host "$scratch/host"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd host
cargo check --offline --quiet
