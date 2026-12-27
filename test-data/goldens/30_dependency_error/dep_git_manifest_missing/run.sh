#!/bin/sh
set -u
fail() {
  printf '%s\n' "$*" >&2
  exit 1
}
scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || fail "create fixture directory"
cp -R workdir "$scratch/consumer" || fail "copy consumer"
cp -R library "$scratch/repository" || fail "copy repository"
repository="$scratch/repository"
KIO_CACHE_HOME="$scratch/cache"
export KIO_CACHE_HOME
git -C "$repository" init --quiet -b main || fail "initialize repository"
git -C "$repository" add -A || fail "stage fixture"
GIT_AUTHOR_NAME='Kio Test' GIT_AUTHOR_EMAIL='test@kio.invalid' \
GIT_COMMITTER_NAME='Kio Test' GIT_COMMITTER_EMAIL='test@kio.invalid' \
GIT_AUTHOR_DATE='2020-01-01T00:00:00 +0000' \
GIT_COMMITTER_DATE='2020-01-01T00:00:00 +0000' \
  git -C "$repository" commit --quiet -m fixture || fail "commit fixture"
{
  printf 'dep lib;\n\nsource {\n'
  printf '  git "%s";\n  ref "main";\n' "$repository"
  printf '  path "packages/missing/lib.pkg.kio"\n}\n'
} > "$scratch/consumer/lib.dep.kio"
cd "$scratch/consumer" || fail "enter consumer"
for mode in preview fetch; do
  set --
  if [ "$mode" = preview ]; then
    set -- --dry-run
  fi
  "$KIO_BIN" dep fetch "$@" >command.out 2>command.err
  status=$?
  [ "$status" -eq 30 ] || { cat command.err >&2; fail "expected dependency error, got $status"; }
  [ ! -e lib.lock.kio ] || fail "invalid selector wrote a lock"
  if [ -e deps/orig/lib ] || [ -e deps/remapped/lib ]; then
    fail "invalid selector materialized modules"
  fi
done
cat command.err >&2
exit "$status"
