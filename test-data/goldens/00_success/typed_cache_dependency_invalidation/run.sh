#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")

mkdir "$scratch/pkg"
cp -R workdir/. "$scratch/pkg/"
cd "$scratch/pkg" || exit

probe() {
  grep -E '^typed-cache: (hit|miss) ' "$1" \
    | sed -E 's/[0-9a-f]{64}/<key>/g' \
    | sort
}

key_for() {
  awk -v module="$2" '$1 == "typed-cache:" && $4 == module { print $5; exit }' "$1"
}

# This case audits cold/warm cache transitions, so it must not inherit the
# harness's run-scoped cross-package typed-cache root.
KIO_DEBUG_TYPED_CACHE_ROOT='' KIO_DEBUG_TYPED_CACHE=1 KIO_DEBUG_WRITE_TYPED_CACHE=1 "$KIO_BIN" check 2>cold.err

perl -0pi -e 's/pub fn run\(\) \{ helper\(\) \}/pub fn run() { let _ = (); helper() }/' src/b.kio
KIO_DEBUG_TYPED_CACHE_ROOT='' KIO_DEBUG_TYPED_CACHE=1 KIO_DEBUG_WRITE_TYPED_CACHE=1 "$KIO_BIN" check 2>edit_b.err

perl -0pi -e 's/pub fn helper\(\) \{ \(\) \}/pub fn helper2() { () }\n\npub fn helper() { helper2() }/' src/a.kio
KIO_DEBUG_TYPED_CACHE_ROOT='' KIO_DEBUG_TYPED_CACHE=1 KIO_DEBUG_WRITE_TYPED_CACHE=1 "$KIO_BIN" check 2>edit_a.err

cold_a=$(key_for cold.err a)
edit_b_a=$(key_for edit_b.err a)
edit_b_b=$(key_for edit_b.err b)
edit_a_a=$(key_for edit_a.err a)
edit_a_b=$(key_for edit_a.err b)

if [ -z "$cold_a" ] || [ "$cold_a" != "$edit_b_a" ]; then
  printf 'typed_cache_dependency_invalidation: unchanged dependency key moved\n' >&2
  exit 1
fi
if [ -z "$edit_b_b" ] || [ "$edit_b_b" = "$edit_a_b" ]; then
  printf 'typed_cache_dependency_invalidation: dependency edit did not move consumer key\n' >&2
  exit 1
fi
if [ -z "$edit_a_a" ] || [ "$edit_b_a" = "$edit_a_a" ]; then
  printf 'typed_cache_dependency_invalidation: source edit did not move dependency key\n' >&2
  exit 1
fi

printf 'cold cache log:\n'
probe cold.err
printf 'edit-b cache log:\n'
probe edit_b.err
printf 'edit-a cache log:\n'
probe edit_a.err
