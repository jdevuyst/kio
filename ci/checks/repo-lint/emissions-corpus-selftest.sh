#!/bin/sh
# shellcheck disable=SC2016
# Focused fixtures for the conventional emissions-corpus structure.

set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
scratch_parent=${TMPDIR:-"$REPO_ROOT/target"}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "$scratch_parent/emissions-corpus-selftest.XXXXXX") || exit 2
trap 'rm -rf "$scratch"' EXIT INT TERM HUP

repo=$scratch/repo
mkdir -p "$repo/ci/checks/repo-lint" "$repo/ci/checks/orchestrators/lib" "$repo/specs/backends"
LINT=$repo/ci/checks/repo-lint/emissions-corpus.sh
cp "$REPO_ROOT/ci/checks/repo-lint/emissions-corpus.sh" "$LINT"
cp "$REPO_ROOT/ci/checks/orchestrators/lib/emissions-contract.sh" "$repo/ci/checks/orchestrators/lib/"
cp "$REPO_ROOT"/specs/backends/*.md "$repo/specs/backends/"

make_case() {
  mc_root=$1
  mc_backend=$2
  mc_case=$mc_root/$mc_backend/${3:-case}
  mc_subject=${4:-HOST_INTERFACE}
  mkdir -p "$mc_case/workdir"
  printf 'build {\n  target %s {\n    out "out/%s/";\n  }\n}\n' \
    "$mc_backend" "$mc_backend" >"$mc_case/workdir/case.pkg.kio"
  printf 'mod main;\n' >"$mc_case/workdir/main.kio"
  printf '%s\n' \
    '#!/bin/sh' \
    'set -eu' \
    'scratch=$(mktemp -d "${TMPDIR:?}/emissions.fixture.XXXXXX")' \
    'trap '\''rm -rf "$scratch"'\'' EXIT INT TERM HUP' \
    'cp -R workdir "$scratch/workdir"' \
    'cd "$scratch/workdir"' \
    '"${KIO_BIN:?}" build "${KIO_TARGET:?}"' >"$mc_case/run.sh"
  : >"$mc_case/expected.stdout"
  : >"$mc_case/expected.stderr.ignore"
  printf '0\n' >"$mc_case/expected.exit"
  : >"$mc_case/$mc_subject"
  if [ "$mc_subject" = HOST_INTERFACE ]; then
    mkdir "$mc_case/host"
    : >"$mc_case/host/client"
  fi
}

baseline=$scratch/baseline
mkdir "$baseline"
: >"$baseline/README.md"
for spec in "$repo"/specs/backends/*.md; do
  backend=${spec##*/}
  backend=${backend%.md}
  case "$backend" in
    README) ;;
    ts|python)
      make_case "$baseline" "$backend" case ARTIFACT_SHAPE
      make_case "$baseline" "$backend" host_interface
      ;;
    *) make_case "$baseline" "$backend" ;;
  esac
done

fixture=$scratch/fixture
reset_fixture() {
  rm -rf "$fixture"
  cp -R "$baseline" "$fixture"
}

lint_log=$scratch/lint.log
run_lint() {
  KIO_EMISSIONS_CORPUS_ROOT=$fixture sh "$LINT" >"$lint_log" 2>&1
}

expect_pass() {
  if ! run_lint; then
    printf 'emissions-corpus-selftest: rejected %s\n' "$1" >&2
    sed -n '1,120p' "$lint_log" >&2
    exit 1
  fi
}

expect_fail() {
  ef_status=0
  run_lint || ef_status=$?
  if [ "$ef_status" -eq 0 ] || ! grep -Eq "$2" "$lint_log"; then
    printf 'emissions-corpus-selftest: failed expectation: %s\n' "$1" >&2
    sed -n '1,120p' "$lint_log" >&2
    exit 1
  fi
}

reset_fixture
expect_pass 'baseline corpus'

: >"$repo/specs/backends/roster_probe.md"
expect_fail 'new backend spec with stale emissions roster' 'backend spec has no emissions roster entry: roster_probe'
rm "$repo/specs/backends/roster_probe.md"

mv "$repo/specs/backends/rust.md" "$scratch/rust.md"
expect_fail 'stale emissions roster entry' 'emissions roster entry has no backend spec: rust'
mv "$scratch/rust.md" "$repo/specs/backends/rust.md"

rm -rf "$fixture/ts/host_interface"
expect_fail 'backend with artifact-shape evidence only' 'ts must contain at least one HOST_INTERFACE case'

reset_fixture
sed 's/target js/target (js, "js")/' "$fixture/js/case/workdir/case.pkg.kio" \
  >"$fixture/js/case/workdir/case.new"
mv "$fixture/js/case/workdir/case.new" "$fixture/js/case/workdir/case.pkg.kio"
expect_pass 'paired header selects the bucket backend'

sed 's/(js, "js")/(rust, "js")/' "$fixture/js/case/workdir/case.pkg.kio" \
  >"$fixture/js/case/workdir/case.new"
mv "$fixture/js/case/workdir/case.new" "$fixture/js/case/workdir/case.pkg.kio"
expect_fail 'paired header uses backend rather than name' 'target must be js'

reset_fixture
sed 's/target js/target (js, "web")/' "$fixture/js/case/workdir/case.pkg.kio" \
  >"$fixture/js/case/workdir/case.new"
mv "$fixture/js/case/workdir/case.new" "$fixture/js/case/workdir/case.pkg.kio"
expect_fail 'fixed build command needs the conventional target name' 'target name must match the backend'

reset_fixture
mv "$fixture/js" "$fixture/lua"
expect_fail 'unknown backend' 'unknown corpus-root entry: lua'

reset_fixture
mv "$fixture/js/case" "$fixture/js/bad-name"
expect_fail 'nonconventional case name' 'not a conventional case name'

reset_fixture
rm "$fixture/js/case/HOST_INTERFACE"
expect_fail 'missing marker' 'exactly one empty HOST_INTERFACE or ARTIFACT_SHAPE'

reset_fixture
: >"$fixture/js/case/ARTIFACT_SHAPE"
expect_fail 'two markers' 'exactly one empty HOST_INTERFACE or ARTIFACT_SHAPE'

reset_fixture
printf 'x\n' >"$fixture/js/case/HOST_INTERFACE"
expect_fail 'nonempty marker' 'must be an empty regular file'

reset_fixture
printf '1\n' >"$fixture/js/case/expected.exit"
expect_fail 'nonzero exit' 'expected.exit must contain exactly 0'

reset_fixture
rm "$fixture/js/case/expected.exit"
expect_fail 'missing exit oracle' 'expected.exit must contain exactly 0'

reset_fixture
rm "$fixture/js/case/expected.stdout"
expect_fail 'missing stdout oracle' 'missing expected.stdout'

reset_fixture
: >"$fixture/js/case/expected.stderr"
expect_fail 'two stderr policies' 'exactly one expected.stderr policy'

reset_fixture
: >"$fixture/js/case/run.args"
expect_fail 'second execution mode' 'must use run.sh only'

reset_fixture
rm -rf "$fixture/js/case/host"
expect_fail 'HOST_INTERFACE without host' 'must contain host/'

reset_fixture
mkdir "$fixture/ts/case/host"
expect_fail 'ARTIFACT_SHAPE with host' 'must not contain host/'

reset_fixture
ln -s main.kio "$fixture/js/case/workdir/link.kio"
expect_fail 'symlink' 'must not contain symlinks'

reset_fixture
mkdir "$fixture/js/case/workdir/out"
expect_fail 'tracked output tree' 'must not contain an out/ tree'

reset_fixture
printf '%s\n' '"$KIO_RUNNER" out/js' >>"$fixture/js/case/run.sh"
expect_fail 'runner use' 'must not use a KIO runner'

reset_fixture
printf '%s\n' 'cd workdir' >>"$fixture/js/case/run.sh"
expect_fail 'tracked workdir cd' 'must not change into the tracked workdir'

reset_fixture
sed '/^scratch=/d' "$fixture/js/case/run.sh" >"$fixture/js/case/run.new"
mv "$fixture/js/case/run.new" "$fixture/js/case/run.sh"
expect_fail 'missing scratch' 'must create canonical TMPDIR scratch'

reset_fixture
sed '/^trap /d' "$fixture/js/case/run.sh" >"$fixture/js/case/run.new"
mv "$fixture/js/case/run.new" "$fixture/js/case/run.sh"
expect_fail 'missing cleanup' 'must directly trap cleanup'

reset_fixture
sed '/^cp -R workdir/d' "$fixture/js/case/run.sh" >"$fixture/js/case/run.new"
mv "$fixture/js/case/run.new" "$fixture/js/case/run.sh"
expect_fail 'missing copy' 'must directly copy workdir into scratch'

reset_fixture
sed '/KIO_BIN.*build/d' "$fixture/js/case/run.sh" >"$fixture/js/case/run.new"
mv "$fixture/js/case/run.new" "$fixture/js/case/run.sh"
expect_fail 'missing build' 'must directly build KIO_TARGET'

reset_fixture
cp "$fixture/js/case/workdir/case.pkg.kio" "$fixture/js/case/workdir/two.pkg.kio"
expect_fail 'two root manifests' 'exactly one root workdir/.*pkg.kio'

reset_fixture
sed 's/target js/target ts/' "$fixture/js/case/workdir/case.pkg.kio" \
  >"$fixture/js/case/workdir/case.new"
mv "$fixture/js/case/workdir/case.new" "$fixture/js/case/workdir/case.pkg.kio"
expect_fail 'root target mismatch' 'target must be js'

reset_fixture
printf '  target rust {\n  }\n' >>"$fixture/js/case/workdir/case.pkg.kio"
expect_fail 'multiple root targets' 'must declare exactly one build target'

reset_fixture
mkdir "$fixture/python/case/workdir/nested"
cp "$fixture/python/case/workdir/case.pkg.kio" \
  "$fixture/python/case/workdir/nested/nested.pkg.kio"
expect_fail 'nested ARTIFACT_SHAPE manifest' 'nested manifests are allowed only for HOST_INTERFACE'

reset_fixture
mkdir "$fixture/js/case/workdir/nested"
cp "$fixture/js/case/workdir/case.pkg.kio" \
  "$fixture/js/case/workdir/nested/nested.pkg.kio"
expect_pass 'same-target nested HOST_INTERFACE manifest'

sed 's/target js/target rust/' "$fixture/js/case/workdir/nested/nested.pkg.kio" \
  >"$fixture/js/case/workdir/nested/nested.new"
mv "$fixture/js/case/workdir/nested/nested.new" \
  "$fixture/js/case/workdir/nested/nested.pkg.kio"
expect_fail 'nested target mismatch' 'nested manifest .* target must be js'

printf 'emissions-corpus-selftest: ok\n'
