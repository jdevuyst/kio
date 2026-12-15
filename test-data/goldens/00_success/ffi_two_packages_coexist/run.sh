#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/golden.two-packages-coexist.XXXXXX") || {
  printf 'cannot make scratch dir\n' >&2
  exit 1
}
cp -R workdir/pkg_alpha workdir/pkg_beta "$scratch/" || exit 1

for pkg in pkg_alpha pkg_beta; do
  (
    cd "$scratch/$pkg" || exit 1
    "$KIO_BIN" test >/dev/null || exit
    "$KIO_BIN" build "$KIO_TARGET" || exit
  ) || exit 1
done

if [ "$KIO_TARGET" = haskell ]; then
  "$KIO_RUNNER" \
    --package-name pkg_alpha \
    --artifact-namespace KioRunnerHostA \
    --package-name pkg_beta \
    --protocol coexist \
    "$scratch/pkg_alpha/out/$KIO_TARGET" \
    "$scratch/pkg_beta/out/$KIO_TARGET"
  exit
fi

"$KIO_RUNNER" \
  --package-name pkg_alpha \
  --package-name pkg_beta \
  --protocol coexist \
  "$scratch/pkg_alpha/out/$KIO_TARGET" \
  "$scratch/pkg_beta/out/$KIO_TARGET"
