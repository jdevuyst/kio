#!/bin/sh
# SUBJECT: Haskell scopes literal constraints to the exact host type and the functions that use it.
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"
mkdir -p "$scratch/logs"

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch"
printf 'packages: workdir/out/haskell host\nactive-repositories: :none\n' > cabal.project

cabal v2-build --offline -v0 lib:safe lib:constrained
if cabal v2-build --offline -v0 lib:unsatisfied >logs/unsatisfied.stdout 2>logs/unsatisfied.stderr; then
  printf 'scoped_role_constraints: literal-using call accepted a host without Num\n' >&2
  exit 1
fi
if ! grep -Fq 'Num' logs/unsatisfied.stderr || ! grep -Fq 'ProducerCount' logs/unsatisfied.stderr; then
  printf 'scoped_role_constraints: literal call failed for an unrelated reason\n' >&2
  cat logs/unsatisfied.stderr >&2
  exit 1
fi
