#!/bin/sh
# SUBJECT: Haskell requires a host-type equation for every live declaration in a wide public contract.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.wide-host-types.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out"
mkdir -p "$scratch/logs"

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch"
printf 'packages: workdir/out/haskell host\nactive-repositories: :none\n' > cabal.project

cabal v2-build --offline -v0 lib:full
if cabal v2-build --offline -v0 lib:missing >logs/missing.stdout 2>logs/missing.stderr; then
  printf 'wide_host_type_contract: missing T64 equation unexpectedly compiled\n' >&2
  exit 1
fi
if ! grep -Fq 'api/T64' logs/missing.stderr; then
  printf 'wide_host_type_contract: missing-host fixture failed for an unrelated reason\n' >&2
  cat logs/missing.stderr >&2
  exit 1
fi
