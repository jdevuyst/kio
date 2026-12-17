#!/bin/sh
# SUBJECT: A callback retains its original host when relayed through nested calls between instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

export CABAL_DIR="$scratch/cabal"
unset CABAL_CONFIG
printf 'packages: workdir/out/haskell host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:driver >build.log 2>&1 || { cat build.log >&2; exit 1; }
"$(cabal list-bin --offline exe:driver)"
