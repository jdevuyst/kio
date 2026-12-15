#!/bin/sh
# SUBJECT: A source host type named Either and a native sum coexist in its host class.
# CONTRACT: specs/backends/haskell.md, host type bindings and public modules.
set -eu
scratch=$PWD
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:host-test >&2
bin=$(cabal list-bin --offline exe:host-test)
"$bin"
