#!/bin/sh
set -u

fail() {
  printf '%s\n' "$*" >&2
  exit 1
}

command -v git >/dev/null 2>&1 || fail "git is required for this test"

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || fail "cannot make scratch dir"

KIO_CACHE_HOME="$scratch/kio-cache"
export KIO_CACHE_HOME
unset XDG_CACHE_HOME

cp -R workdir "$scratch/consumer" || fail "cannot copy consumer"
cp -R library "$scratch/library" || fail "cannot copy library fixture"

GIT_AUTHOR_NAME='Kio Test'
GIT_AUTHOR_EMAIL='test@kio.invalid'
GIT_COMMITTER_NAME='Kio Test'
GIT_COMMITTER_EMAIL='test@kio.invalid'
export GIT_AUTHOR_NAME GIT_AUTHOR_EMAIL GIT_COMMITTER_NAME GIT_COMMITTER_EMAIL

src="$scratch/library/greetlib"

# --- Commit A: the sealed v1 contract (first + second). ---
(
  cd "$src" || exit 1
  git init --quiet -b main . || exit 1
  git add -A || exit 1
  GIT_AUTHOR_DATE='2020-01-01T00:00:00 +0000' \
  GIT_COMMITTER_DATE='2020-01-01T00:00:00 +0000' \
    git commit --quiet -m 'commit A' || exit 1
) || fail "cannot assemble commit A"

bare="$scratch/greetlib.git"
git clone --quiet --bare "$src" "$bare" || fail "cannot make bare repo"
sha_a=$(git --git-dir="$bare" rev-parse HEAD) || fail "cannot read commit A"

# --- Pin the consumer to commit A. ---
cat > "$scratch/consumer/greetlib.dep.kio" <<EOF
dep greetlib;

source {
  git "$bare";
  ref "main";
}
EOF

cd "$scratch/consumer" || fail "cannot enter consumer"
"$KIO_BIN" dep fetch >/dev/null 2>fetch.err || {
  printf 'initial dep fetch failed:\n' >&2
  cat fetch.err >&2
  exit 1
}
lock="greetlib.lock.kio"
grep -q "commit \"$sha_a\";" "$lock" || fail "lockfile not pinned to A; lockfile:
$(cat "$lock")"
sig_a=$(grep 'sig ' "$lock") || fail "lockfile recorded no sig at A"

# --- Commit B: compatible superset (add `third`), sealed v2. ---
cp "$scratch/library/commitB/greet.kio" "$src/src/greet.kio" || fail "cannot apply B greet"
cp "$scratch/library/commitB/greetlib.sig.kio" "$src/greetlib.sig.kio" || fail "cannot apply B sig"
(
  cd "$src" || exit 1
  git add -A || exit 1
  GIT_AUTHOR_DATE='2020-01-02T00:00:00 +0000' \
  GIT_COMMITTER_DATE='2020-01-02T00:00:00 +0000' \
    git commit --quiet -m 'commit B' || exit 1
  git push --quiet "$bare" main || exit 1
) || fail "cannot assemble + publish commit B"
sha_b=$(git --git-dir="$bare" rev-parse HEAD) || fail "cannot read commit B"
[ "$sha_a" != "$sha_b" ] || fail "commits A and B unexpectedly share a SHA"

# --- Subject: a compatible re-pin proceeds silently. ---
"$KIO_BIN" dep update >update.out 2>update.err
rc=$?
[ "$rc" -eq 0 ] || fail "dep update should succeed on a compatible move (exit $rc); stderr:
$(cat update.err)"

# The gate emits no warning on a compatible move.
if grep -q 'breaking' update.err; then
  fail "compatible update unexpectedly warned about a breaking change:
$(cat update.err)"
fi

# The command reported the A -> B move.
short_a=$(printf '%s' "$sha_a" | cut -c1-12)
short_b=$(printf '%s' "$sha_b" | cut -c1-12)
grep -q "\`greetlib\` (git): $short_a -> $short_b" update.out \
  || fail "dep update did not report the $short_a -> $short_b move; output:
$(cat update.out)"

# The lock advanced to B, and its recorded contract digest changed.
grep -q "commit \"$sha_b\";" "$lock" || fail "lockfile not re-pinned to B; lockfile:
$(cat "$lock")"
sig_b=$(grep 'sig ' "$lock")
[ "$sig_a" != "$sig_b" ] \
  || fail "recorded sig digest did not change across the compatible re-pin ($sig_a)"

git diff --no-index --ignore-cr-at-eol -- "$scratch/library/commitB/greet.kio" deps/orig/greetlib/greet.kio >&2 \
  || fail "did not materialize greetlib at commit B"

# --- Build + run the consumer against the re-pinned dependency, to
# confirm the new commit materializes and the consumer links against it.
# Its stdout is the golden's expected.stdout. ---
"$KIO_BIN" build "$KIO_TARGET" >/dev/null 2>build.err || {
  printf 'build failed after re-pin:\n' >&2
  cat build.err >&2
  exit 1
}
"$KIO_RUNNER" --protocol testapi-print "out/$KIO_TARGET"
