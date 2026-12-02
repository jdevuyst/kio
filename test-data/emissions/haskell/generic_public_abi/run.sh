#!/bin/sh
# SUBJECT: Haskell's public facade preserves generic, higher-rank, existential, structural, and nominal boundary types.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.generic-public-abi.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
rm -rf "$scratch/workdir/out"

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:generic-abi-host-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
"$(cabal list-bin --offline exe:generic-abi-host-test)"

expect_public_rejection() {
  epr_host=$1
  epr_identity=$2
  epr_log=$scratch/$epr_host.stderr
  if cabal v2-exec --offline -- ghc -v0 -fforce-recomp -fno-code \
    -package generic-public-abi -i"$scratch/host" \
    "$scratch/host/$epr_host.hs" >"$scratch/$epr_host.stdout" 2>"$epr_log"; then
    printf 'generic_public_abi: %s unexpectedly compiled\n' "$epr_host" >&2
    exit 1
  fi
  if ! grep -Fq "$epr_identity" "$epr_log"; then
    printf 'generic_public_abi: %s failed for an unrelated reason\n' "$epr_host" >&2
    cat "$epr_log" >&2
    exit 1
  fi
}

for host in Wrong PrivatePack PrivateTree PackConstructor TreeConstructor HiddenWriteProjector HiddenReadConstructor RawReadConstructor; do
  case "$host" in
    Wrong) identity=Bool ;;
    PrivatePack) identity=PublicAbi.Modules.Private_pack ;;
    PrivateTree) identity=PublicAbi.Modules.Private_tree ;;
    PackConstructor) identity=Pack ;;
    TreeConstructor) identity=Tree ;;
    HiddenWriteProjector) identity=WriteOnly.get ;;
    HiddenReadConstructor) identity=ReadOnly.mk ;;
    RawReadConstructor) identity=Api.Read_only ;;
  esac
  expect_public_rejection "$host" "$identity"
done
