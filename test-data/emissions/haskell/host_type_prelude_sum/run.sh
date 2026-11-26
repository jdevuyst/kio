#!/bin/sh
# SUBJECT: A source host type named Either and a native sum coexist in its host class.
# CONTRACT: specs/backends/haskell.md, host type bindings and public modules.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.host-type-prelude-sum.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:host-test >&2
bin=$(cabal list-bin --offline exe:host-test)
"$bin"
