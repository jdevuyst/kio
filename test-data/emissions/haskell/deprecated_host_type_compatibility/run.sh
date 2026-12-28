#!/bin/sh
# SUBJECT: Haskell retains a removed host-type family as optional while every live family remains required and kind-correct.
# Literal backticks below are part of the asserted generated diagnostic.
# shellcheck disable=SC2016
set -eu

scratch=$PWD
rm -rf "$scratch/workdir/out"
mkdir -p "$scratch/logs"

cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
cd "$scratch"
printf 'packages: workdir/out/haskell host\nactive-repositories: :none\npackage app\n  ghc-options: -Werror=deprecations\n' > cabal.project

legacy_deprecation='host type `api/Legacy` removed at signature v2'
cabal v2-build --offline -v0 lib:oldhost --ghc-options=-Wdeprecations 2>logs/OldHost.stderr || {
  cat logs/OldHost.stderr >&2
  exit 1
}
grep -qF 'host method removed at signature v2' logs/OldHost.stderr || {
  printf 'deprecated_host_type_compatibility: calling the retired method did not warn\n' >&2
  cat logs/OldHost.stderr >&2
  exit 1
}
for notice in 'host class retained for removed methods' 'views for method removed at signature v2'; do
  grep -qF "$notice" logs/OldHost.stderr || {
    printf 'missing deprecation warning for %s\n' "$notice" >&2
    cat logs/OldHost.stderr >&2
    exit 1
  }
done
grep -qF "$legacy_deprecation" logs/OldHost.stderr || {
  printf 'deprecated_host_type_compatibility: old host equation did not trigger the retained family deprecation\n' >&2
  cat logs/OldHost.stderr >&2
  exit 1
}
cabal v2-build --offline -v0 lib:newhost --ghc-options=-Werror=deprecations
cabal v2-build --offline -v0 lib:parametrichost lib:stuckfamilyhost

expect_missing_contract() {
  emc_host=$1
  emc_identity=$2
  emc_component=$3
  emc_log=$scratch/logs/$emc_host.stderr
  if cabal v2-build --offline -v0 "lib:$emc_component" >"$scratch/logs/$emc_host.stdout" 2>"$emc_log"; then
    printf 'deprecated_host_type_compatibility: %s unexpectedly compiled\n' "$emc_host" >&2
    exit 1
  fi
  if ! grep -Fq "$emc_identity" "$emc_log"; then
    printf 'deprecated_host_type_compatibility: %s failed for an unrelated reason\n' "$emc_host" >&2
    cat "$emc_log" >&2
    exit 1
  fi
}
expect_missing_contract MissingScalarHost 'api/Scalar' missingscalarhost
expect_missing_contract MissingArrayHost 'api/Array' missingarrayhost
expect_missing_contract MissingTransformerHost 'api/Transformer' missingtransformerhost
expect_missing_contract HigherKindedHost HigherKindedTypes higherkindedhost
