#!/bin/sh
# SUBJECT: Live and retained callable product domains expose native flat views.
# CONTRACT: specs/backends/haskell.md, boundary views and patterns.
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
printf 'packages: out/haskell ../host\nactive-repositories: :none\n' > cabal.project
cabal v2-build --offline exe:head-domain-views-test >"$scratch/build.log" 2>&1 || { cat "$scratch/build.log" >&2; exit 1; }
grep -Fq 'views for method removed at signature v2' "$scratch/build.log" || {
  printf 'the retired input pattern did not warn\n' >&2
  cat "$scratch/build.log" >&2
  exit 1
}
if grep -Fq -e 'host class retained for removed methods' -e 'type class retained for removed host declarations' "$scratch/build.log"; then
  printf 'the owner still has a live method\n' >&2
  exit 1
fi
"$(cabal list-bin --offline exe:head-domain-views-test)"
