#!/bin/sh
# Exercise selection and execution plumbing with deterministic fake tools.
set -eu
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH='' cd -- "$script_dir/../../.." && pwd)
scratch_parent=${TMPDIR:-$repo_root/target}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "$scratch_parent/baseline-environments-selftest.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM
fail() { printf 'baseline-environments-selftest: %s\n' "$*" >&2; exit 1; }
mkdir -p "$scratch/ci/infra" "$scratch/bin" "$scratch/tmp" "$scratch/cases/ordinary/workdir/out" \
  "$scratch/cases/fixed/workdir" "$scratch/cases/custom/workdir" "$scratch/cache"
cp "${RUN_TESTS_SH:-$repo_root/ci/run-tests.sh}" "$scratch/ci/run-tests.sh"
cp "$repo_root/ci/infra/"baseline-* "$repo_root/ci/infra/python.sh" "$repo_root/ci/infra/kio-compiler-proxy.sh" \
  "$repo_root/ci/infra/native-compiler-proxy.sh" "$repo_root/ci/infra/test-runner-identity-proxy.sh" \
  "$scratch/ci/infra/"
cp "$repo_root/ci/install-target-language-toolchains.sh" "$scratch/ci/"
cp "$repo_root/ci/infra/check-retained-output.sh" "$repo_root/ci/infra/typed-output-check.mjs" "$scratch/ci/infra/"
cp "$repo_root/ci/infra/check-baseline-compatibility.sh" "$scratch/ci/infra/"
mkdir -p "$scratch/ci/infra/backend-compatibility/retained"
cp -RP "$repo_root/ci/infra/backend-compatibility/retained/0.2.2" "$scratch/ci/infra/backend-compatibility/retained/"
cp "$repo_root/ci/infra/backend-compatibility/retained-node-host.mjs" \
  "$repo_root/ci/infra/backend-compatibility/node-module-context.json" "$scratch/ci/infra/backend-compatibility/"
cat >"$scratch/ci/infra/sccache.sh" <<'EOF'
kio_configure_sccache_environment() { :; }
kio_ensure_sccache_ready() { :; }
kio_any_sccache_wrapper() { return 1; }
EOF
cat >"$scratch/ci/schedule.sh" <<'EOF'
#!/bin/sh
set -eu
case "$1" in
  --prepare) printf '%s/bin/runner\n' "$FIXTURE_ROOT"; exit 0 ;;
  --state-dir) printf '%s/schedule-state\n' "$FIXTURE_ROOT"; exit 0 ;;
  --available-parallelism) printf '1\n'; exit 0 ;;
  --readiness) exit 0 ;;
  --supervise)
    shift
    drained=
    while [ "$1" != -- ]; do
      case "$1" in --drained-marker) drained=$2 ;; esac
      shift 2
    done
    shift
    status=0; "$@" || status=$?
    : >"$drained"
    exit "$status" ;;
  --resource) shift 2 ;;
esac
[ "$1" != -- ] || shift
exec "$@"
EOF
cat >"$scratch/ci/impl-toolchain.sh" <<'EOF'
#!/bin/sh
set -eu
case "$1" in supported-languages) printf 'js\nts\n'; exit ;; esac
operation=$1 language=$2 environment=$4
printf '%s %s %s\n' "$operation" "$language" "$environment" >>"$FIXTURE_ROOT/provision.calls"
case "$operation" in
  toolchain-verify)
    [ "${FIXTURE_MISSING:-}" != "$environment" ] || exit 2 ;;
  toolchain-env)
    [ "${FIXTURE_MISSING:-}" != "$environment" ] || exit 2
    printf "export PATH='%s/tools/%s/bin:%s'\n" "$FIXTURE_ROOT" "$environment" "$PATH"
    printf "export KIO_TOOLCHAIN_ENVIRONMENT='%s' KIO_TOOLCHAIN_IDENTITY='fixture-%s'\n" "$environment" "$environment" ;;
  toolchain-plan|toolchain-install) printf 'fixture tool %s/%s\n' "$language" "$environment" ;;
  toolchain-exec)
    shift 4
    [ "$1" = -- ] || exit 2
    shift
    export KIO_TOOLCHAIN_ENVIRONMENT=$environment
    exec "$@" ;;
  *) exit 2 ;;
esac
EOF
cat >"$scratch/bin/kio" <<'EOF'
#!/bin/sh
set -eu
case "${1:-}:${2:-}" in
  cache:*) exit 0 ;;
  dep:fetch)
    case "$PWD" in "$FIXTURE_ROOT/cases/"*) ;; *) exit 91 ;; esac
    printf '%s\n' "$PWD" >>"$FIXTURE_ROOT/fetch.calls"; exit 0 ;;
  debug:baseline-package)
    printf '%s %s %s\n' "$3" "$4" "$5" >>"$FIXTURE_ROOT/rewrite.calls"
    sed "s/baseline latest/baseline $5/" "$3"; exit 0 ;;
  test:*) exit 0 ;;
  build:*)
    printf '%s %s\n' "$PWD" "$KIO_TOOLCHAIN_ENVIRONMENT" >>"$FIXTURE_ROOT/build.calls"
    case "$PWD" in */ordinary/workdir) exit 92 ;; esac
    [ -f materialized.kio ]
    [ ! -f out/stale ]
    if [ -f baseline-links-fixture ]; then
      [ -f external.kio ] || { printf 'missing external source in baseline copy\n' >&2; exit 94; }
      [ ! -L external.kio ]
      [ "$(cat external.kio)" = 'shared source' ]
      printf 'private mutation\n' >external.kio
      newline_directory=$(printf 'prefix with spaces\n..')
      [ -f "$newline_directory/leaf.kio" ] && [ ! -L "$newline_directory/leaf.kio" ]
      [ "$(cat "$newline_directory/leaf.kio")" = 'shared source' ]
      [ -L directory.kio ] && [ -d directory.kio ] && [ ! -f directory.kio ]
      [ -L cycle-a.kio ] && [ ! -f cycle-a.kio ]
      [ -L cycle-b.kio ] && [ ! -f cycle-b.kio ]
      printf 'relocated collision\n' >../../../missing.kio
      [ -L dangling.kio ] && [ ! -f dangling.kio ]
    fi
    exit 0 ;;
esac
exit 93
EOF
cat >"$scratch/bin/runner" <<'EOF'
#!/bin/sh
printf 'ok\n'
EOF
cat >"$scratch/check.sh" <<'EOF'
#!/bin/sh
# ROUTING: impl
set -eu
case "$PWD" in
  */fixed) grep -q 'baseline latest' workdir/example.pkg.kio ;;
  */workdir-link) grep -q 'baseline latest' workdir/example.pkg.kio ;;
  */custom) exit 0 ;;
  *)
    grep -q 'baseline v5_0' workdir/example.pkg.kio
    [ ! -f workdir/out/stale ]
    tsc --version >>"$FIXTURE_ROOT/checker.calls" ;;
esac
EOF
for environment in development typescript5_0; do
  mkdir -p "$scratch/tools/$environment/bin"
  printf '#!/bin/sh\nprintf "%%s\\n" "%s"\n' "$environment" >"$scratch/tools/$environment/bin/tsc"
  chmod +x "$scratch/tools/$environment/bin/tsc"
done
chmod +x "$scratch/bin/kio" "$scratch/bin/runner"
for name in ordinary fixed custom; do
  printf 'pkg example;\nbuild {\n    target ts {\n        out "out/ts";\n        baseline latest;\n    }\n}\n' >"$scratch/cases/$name/workdir/example.pkg.kio"
  printf 'committed dependency\n' >"$scratch/cases/$name/workdir/materialized.kio"
  printf 'ok\n' >"$scratch/cases/$name/expected.stdout"
  printf '0\n' >"$scratch/cases/$name/expected.exit"
  : >"$scratch/cases/$name/expected.stderr"
done
: >"$scratch/cases/ordinary/run.args"
: >"$scratch/cases/fixed/run.args"
: >"$scratch/cases/fixed/FIXED_BASELINE"
printf '#!/bin/sh\nprintf "ok\\n"\n' >"$scratch/cases/custom/run.sh"
printf 'authored stale output\n' >"$scratch/cases/ordinary/workdir/out/stale"
printf 'shared source\n' >"$scratch/shared.kio"
mkdir "$scratch/shared-directory"
printf 'untraversed source\n' >"$scratch/shared-directory/hidden.kio"
: >"$scratch/cases/ordinary/workdir/baseline-links-fixture"
ln -s ../../../shared.kio "$scratch/cases/ordinary/workdir/external.kio"
ln -s ../../../shared-directory "$scratch/cases/ordinary/workdir/directory.kio"
ln -s ../../../missing.kio "$scratch/cases/ordinary/workdir/dangling.kio"
ln -s cycle-b.kio "$scratch/cases/ordinary/workdir/cycle-a.kio"
ln -s cycle-a.kio "$scratch/cases/ordinary/workdir/cycle-b.kio"
newline_directory=$(printf 'prefix with spaces\n..')
mkdir "$scratch/cases/ordinary/workdir/$newline_directory"
ln -s ../../../../shared.kio "$scratch/cases/ordinary/workdir/$newline_directory/leaf.kio"
export FIXTURE_ROOT="$scratch" KIO_CI_SCHEDULE=DISABLE KIO_CI_SCHEDULER_BIN="$scratch/bin/runner"
export TMPDIR="$scratch/tmp"
unset KIO_DEBUG_SAMPLE_IMPL_SEED KIO_DEBUG_SAMPLE_IMPL_SCOPE KIO_CI_TOOLCHAIN_PROBE
# A local probe must keep the current compiler when only the older
# endpoint is absent. Probe only once per pair, without installing tools.
FIXTURE_MISSING=typescript5_0 sh "$scratch/ci/infra/baseline-environments.sh" \
  probe ts,js sample >"$scratch/status.tsv" 2>"$scratch/probe.log" || fail 'local probe failed'
printf 'js\tdevelopment\tupper\tready\nts\ttypescript5_0\tlower\tmissing\nts\tdevelopment\tupper\tready\n' >"$scratch/expected.tsv"
diff -u "$scratch/expected.tsv" "$scratch/status.tsv" || fail 'wrong available versions'
[ "$(wc -l <"$scratch/provision.calls" | tr -d ' ')" = 3 ] || fail 'wrong probe count'
grep -q 'ts/typescript5_0' "$scratch/probe.log" || fail 'missing environment not reported'
: >"$scratch/provision.calls"
run_fixture() {
  case " $* " in *" --impl-version="*|*" --toolchain-environment="*) ;; *) set -- --impl-version=sample "$@" ;; esac
  sh "$scratch/ci/run-tests.sh" --baseline-environments --sample-impls --impl-seed=7 \
    --cases-dir="$scratch/cases" --cache-base="$scratch/cache" --jobs=1 \
    "--impl-def=name=kio@ts,kio=$scratch/bin/kio,runner=$scratch/bin/runner,target=ts" \
    "--check=$scratch/check.sh" "$@"
}
if ! run_fixture >"$scratch/first.log" 2>&1; then cat "$scratch/first.log" >&2; fail 'fixture execution failed'; fi
[ "$(cat "$scratch/shared.kio")" = 'shared source' ] || fail 'baseline copy wrote through source link'
[ -L "$scratch/cases/ordinary/workdir/external.kio" ] || fail 'source link was replaced'
[ ! -e "$scratch/missing.kio" ] || fail 'baseline copy created the source dangling target'
grep -q 'baseline latest' "$scratch/cases/ordinary/workdir/example.pkg.kio" || fail 'source selector mutated'
[ -f "$scratch/cases/ordinary/workdir/out/stale" ] || fail 'source output removed'
[ "$(wc -l <"$scratch/rewrite.calls" | tr -d ' ')" = 1 ] || fail 'fixed/custom selector subject was rewritten'
[ "$(wc -l <"$scratch/build.calls" | tr -d ' ')" = 2 ] || fail 'ordinary or fixed fixture did not build exactly once'
grep -q 'baseline=source-preserved' "$scratch/first.log" || fail 'preserved selector logged as resolved'
[ -s "$scratch/checker.calls" ] || fail 'selected checker did not execute'
selected_environment=$(awk -F '\t' '$2 == "ordinary" { print $6 }' "$scratch/first.log")
[ "$(sed -n '1p' "$scratch/checker.calls")" = "$selected_environment" ] || fail 'checker ignored selected endpoint'
if ! run_fixture >"$scratch/replay.log" 2>&1; then cat "$scratch/replay.log" >&2; fail 'replay failed'; fi
grep '^baseline-impl-map:' "$scratch/first.log" >"$scratch/first.map"
grep '^baseline-impl-map:' "$scratch/replay.log" >"$scratch/replay.map"
cmp "$scratch/first.map" "$scratch/replay.map" || fail 'seed did not replay choices'
for environment in development typescript5_0; do
  [ "$(grep -c "^toolchain-env ts $environment$" "$scratch/provision.calls" || :)" -le 2 ] || fail 'environment resolved per case'
done
if ! (KIO_DEBUG_SAMPLE_IMPL_SCOPE=checks/orchestrators/contrib-tests \
    run_fixture --impl-seed=0) >"$scratch/contrib.log" 2>&1; then
  cat "$scratch/contrib.log" >&2; fail 'contrib fixture execution failed'
fi
awk -F '\t' '/^baseline-impl-map:/ && $6 != "development" { exit 1 }' "$scratch/contrib.log" || \
  fail 'untrusted contribution scope selected historical endpoint'
if (KIO_DEBUG_SAMPLE_IMPL_SCOPE=checks/orchestrators/contrib-tests \
    run_fixture --toolchain-environment=typescript5_0) >"$scratch/contrib-override.log" 2>&1; then
  fail 'historical environment override bypassed contribution scope'
fi
grep -q 'contribution cases require their upper test environments' "$scratch/contrib-override.log" || \
  fail 'historical contribution override was not diagnosed'
if (FIXTURE_MISSING=development run_fixture) >"$scratch/missing.log" 2>&1; then fail 'missing selected environment passed'; fi
grep -q 'required implementation unavailable: kio@ts' "$scratch/missing.log" || fail 'missing endpoint was not diagnosed'
if run_fixture --impl-seed=00 >"$scratch/invalid.log" 2>&1; then fail 'noncanonical seed passed'; fi
for backend in java haskell; do
  baseline=v21; [ "$backend" != haskell ] || baseline=ghc9_10
  environments=$(sh "$scratch/ci/infra/baseline-environments.sh" resolve "$backend" "$baseline" both)
  [ "$environments" = development ] || fail 'identical endpoint IDs were not deduplicated'
done
if sh "$scratch/ci/infra/baseline-environments.sh" resolve ts v99 lower >/dev/null 2>&1; then fail 'unknown baseline passed'; fi
sh "$scratch/ci/install-target-language-toolchains.sh" ts --baseline v5_0 --endpoint both --plan >"$scratch/installer.log"
grep -q 'fixture tool ts/typescript5_0' "$scratch/installer.log" || fail 'installer omitted minimum'
grep -q 'fixture tool ts/development' "$scratch/installer.log" || fail 'installer omitted current endpoint'
sh "$scratch/ci/install-target-language-toolchains.sh" js ts --for-tests --plan >"$scratch/test-pool.log"
[ "$(grep -c '^fixture tool js/' "$scratch/test-pool.log")" = 1 ] || fail 'ordinary JS pool selected Node endpoints'
grep -q 'fixture tool ts/typescript5_0' "$scratch/test-pool.log" || fail 'test setup omitted selected checker'
grep -q 'fixture tool ts/development' "$scratch/test-pool.log" || fail 'test setup omitted current checker'
mkdir -p "$scratch/test-data/emissions/ts/rich_typed_host" "$scratch/ci/checks/orchestrators"
: >"$scratch/test-data/emissions/ts/rich_typed_host/HOST_INTERFACE"
cat >"$scratch/ci/checks/orchestrators/emissions-tests.sh" <<'EOF'
#!/bin/sh
printf '%s\n' "$@" >>"$FIXTURE_ROOT/emissions.calls"
EOF
sh "$scratch/ci/infra/check-baseline-compatibility.sh" ts v5_0 --plan >"$scratch/compat-plan.log"
[ ! -e "$scratch/emissions.calls" ] || fail 'compatibility plan executed a case'
sh "$scratch/ci/infra/check-baseline-compatibility.sh" ts v5_0 >"$scratch/compat.log"
[ "$(grep -c '^--toolchain-environment=' "$scratch/emissions.calls")" = 2 ] || fail 'compatibility endpoints did not execute once each'
grep -Fxq -- '--toolchain-environment=typescript5_0' "$scratch/emissions.calls" || fail 'minimum checker endpoint not forwarded'
grep -Fxq -- '--toolchain-environment=development' "$scratch/emissions.calls" || fail 'current checker endpoint not forwarded'
[ "$(grep -Fxc '^ts/rich_typed_host$' "$scratch/emissions.calls")" = 2 ] || fail 'compatibility witness was not exact'
cat >"$scratch/bin/retained-runner" <<'EOF'
#!/bin/sh
set -eu
[ "$1" = --package-name ] && [ "$2" = ffi_export_poly_roundtrip ]
[ "$3" = --protocol ] && [ "$4" = export-poly-roundtrip ]
case "$5" in "$FIXTURE_ROOT/ci/infra/"*) exit 97 ;; esac
[ -f "$5/ffi_export_poly_roundtrip.js" ]
printf 'consumed\n' >>"$FIXTURE_ROOT/retained.calls"
printf 'poly-string\n42\nleft\n'
EOF
chmod +x "$scratch/bin/retained-runner"
sh "$scratch/ci/infra/check-retained-output.sh" js es2020 "$scratch/bin/retained-runner" >"$scratch/retained.log"
[ "$(wc -l <"$scratch/retained.calls" | tr -d ' ')" = 1 ] || fail 'retained output was not consumed once'
printf '\n' >>"$scratch/ci/infra/backend-compatibility/retained/0.2.2/artifacts/js/ffi_export_poly_roundtrip.js"
if sh "$scratch/ci/infra/check-retained-output.sh" js es2020 "$scratch/bin/retained-runner" >"$scratch/integrity.log" 2>&1; then
  fail 'retained artifact mutation passed integrity check'
fi
[ "$(wc -l <"$scratch/retained.calls" | tr -d ' ')" = 1 ] || fail 'corrupt retained output reached runner'
cp "$repo_root/ci/infra/backend-compatibility/retained/0.2.2/artifacts/js/ffi_export_poly_roundtrip.js" \
  "$scratch/ci/infra/backend-compatibility/retained/0.2.2/artifacts/js/ffi_export_poly_roundtrip.js"
printf 'unexpected module\n' >"$scratch/ci/infra/backend-compatibility/retained/0.2.2/artifacts/js/unrecorded.js"
if sh "$scratch/ci/infra/check-retained-output.sh" js es2020 "$scratch/bin/retained-runner" >"$scratch/inventory.log" 2>&1; then
  fail 'unrecorded retained artifact passed integrity check'
fi
grep -q 'frozen file inventory differs' "$scratch/inventory.log" || fail 'unrecorded artifact was not diagnosed'

# Four different output contracts. The first one is supported through v3.
printf 'example tool4 compiler\n' >>"$scratch/ci/infra/baseline-implementations.tsv"
cat >>"$scratch/ci/infra/baseline-environments.tsv" <<'EOF'
example v1 1 3 tool1 tool3
example v2 2 - tool2 -
example v3 3 - tool3 -
example v4 4 - tool4 -
EOF
resolver=$scratch/ci/infra/baseline-environments.sh
[ "$(sh "$resolver" resolve example v1 upper)" = tool3 ] || fail 'ceiling ignored'
[ "$(sh "$resolver" resolve example v2 upper)" = tool4 ] || fail 'latest ignored'
[ "$(sh "$resolver" resolve example v4 both)" = tool4 ] || fail 'identical pins repeated'
sed 's/example tool4 /example tool5 /' "$scratch/ci/infra/baseline-implementations.tsv" >"$scratch/new"
mv "$scratch/ci/infra/baseline-implementations.tsv" "$scratch/old"
mv "$scratch/new" "$scratch/ci/infra/baseline-implementations.tsv"
[ "$(sh "$resolver" resolve example v1 upper)" = tool3 ] || fail 'upgrade crossed a ceiling'
[ "$(sh "$resolver" resolve example v2 upper)" = tool5 ] || fail 'uncapped baseline did not advance'
[ "$(sh "$resolver" resolve example v2 lower)" = tool2 ] || fail 'upgrade changed the floor'
mv "$scratch/old" "$scratch/ci/infra/baseline-implementations.tsv"
printf '1\t1\t/cases/example\tkio@example\t/compiler\t/runner\texample\t\t\texample\n' >"$scratch/rows.tsv"
printf '/cases/example\tparametric\n' >"$scratch/policies.tsv"
expand_example() {
  sh "$scratch/ci/infra/baseline-environments.sh" expand "$scratch/rows.tsv" "$scratch/policies.tsv" \
    "$1" "$2" fixture /cases "$scratch/plan.tsv"
  cut -f 11,12 "$scratch/plan.tsv" | tr '\t' ' ' >"$scratch/pairs"
}
printf '%s\n' 'v1 tool1' 'v2 tool2' 'v3 tool3' 'v4 tool4' >"$scratch/lower"
printf '%s\n' 'v1 tool3' 'v2 tool4' 'v3 tool4' 'v4 tool4' >"$scratch/upper"
cat "$scratch/lower" "$scratch/upper" | LC_ALL=C sort -u >"$scratch/both"
for choice in lower upper both; do
  expand_example "$choice" 0
  diff -u "$scratch/$choice" "$scratch/pairs" || fail "wrong version pairs for $choice"
done
: >"$scratch/draws"
seed=0
while [ "$seed" -lt 64 ]; do
  expand_example sample "$seed"
  [ "$(cut -d ' ' -f 1 "$scratch/pairs" | paste -sd , -)" = v1,v2,v3,v4 ] ||
    fail 'version draw did not cover each baseline exactly once'
  cat "$scratch/pairs" >>"$scratch/draws"
  seed=$((seed + 1))
done
LC_ALL=C sort -u "$scratch/draws" >"$scratch/observed"
diff -u "$scratch/both" "$scratch/observed" || fail 'version draws did not cover exactly the eligible pairs'
printf '/cases/example\tcurrent-only\n' >"$scratch/policies.tsv"
expand_example both 0
diff -u "$scratch/upper" "$scratch/pairs" || fail 'contribution policy selected historical tool'

# The local inventory is independent of the developer's installed tools.
# Include a user mise install, an owned install, a duplicate and a bad tool.
local_root="$scratch/local tools"
fake_checker() {
  mkdir -p "$1"
  printf '#!/bin/sh\nnode --version >/dev/null || exit 1\nprintf "Version %s\\n"\n' "$2" >"$1/tsc"
  chmod +x "$1/tsc"
}
fake_checker "$local_root/path" 5.0.2
fake_checker "$local_root/user/installs/npm-typescript/a/node_modules/.bin" 5.0.2
fake_checker "$local_root/user/installs/npm-typescript/b/node_modules/.bin" 5.7.0
fake_checker "$local_root/general/installs/npm-typescript/c/node_modules/.bin" 5.8.1-beta
fake_checker "$local_root/private/mise/data/installs/npm-typescript/d/node_modules/.bin" 6.1.0
fake_checker "$local_root/private/mise/data/installs/npm-typescript/e/node_modules/.bin" 4.9.9
printf '#!/bin/sh\nprintf "v24.0.0\\n"\n' >"$local_root/path/node"
chmod +x "$local_root/path/node"
# shellcheck disable=SC1091
. "$repo_root/ci/infra/python.sh"
python=$(command -v "$CI_PYTHON")
( OS=Windows_NT MSYSTEM=""; . "$scratch/ci/infra/python.sh"; test "$CI_PYTHON" = python )
( OS="" MSYSTEM=MINGW64; . "$scratch/ci/infra/python.sh"; test "$CI_PYTHON" = python )
( OS="" MSYSTEM=""; . "$scratch/ci/infra/python.sh"; test "$CI_PYTHON" = python3 )
local_inventory() {
  # Simulate Windows text output. The shell reads the last field literally.
  PATH="$local_root/path" HOME="$local_root" MISE_DATA_DIR="$local_root/user" \
    KIO_GENERAL_MISE_DATA_DIR="$local_root/general" KIO_TOOLCHAINS_ROOT="$local_root/private" \
    "$python" -c '
import runpy, sys
sys.stdout.reconfigure(newline="\r\n")
sys.argv.pop(0)
runpy.run_path(sys.argv[0], run_name="__main__")
' "$scratch/ci/infra/baseline-local.py" ts <<'EOF'
ts v5_0 lower upper checker 5.0 5
ts later lower upper checker 5.7 -
ts future lower upper checker 7 -
EOF
}
printf '%s\n' 'v5_0 5.0.2' 'v5_0 5.7.0' 'later 5.7.0' 'later 6.1.0' 'future missing' >"$scratch/expected"
check_local_checker() {
  local_inventory >"$scratch/inventory.tsv" 2>"$scratch/local.log" || { cat "$scratch/local.log" >&2; fail 'local discovery'; }
  awk -F '\t' '$4 == "ready" { split($2, id, "-"); print $5, id[2] }
               $4 == "missing" { print $2, "missing" }' "$scratch/inventory.tsv" >"$scratch/observed"
  diff -u "$scratch/expected" "$scratch/observed" || fail 'wrong installed versions, bounds or duplicates'
  # Force a non-default checker and inspect the actual worker.
  awk -F '\t' '$5 == "v5_0" && $2 ~ /^local-5[.]7[.]0-/' "$scratch/inventory.tsv" >"$scratch/one.tsv"
  : >"$scratch/checker.calls"
  (PATH="$local_root/path:$PATH" KIO_CI_TOOLCHAIN_PROBE="$scratch/one.tsv" \
      run_fixture --impl-version=any '^ordinary$') >"$scratch/local-run.log" 2>&1 || {
    cat "$scratch/local-run.log" >&2; fail 'local checker execution failed'
  }
  [ "$(cat "$scratch/checker.calls")" = 'Version 5.7.0' ] || fail 'did not run selected local checker'
}
check_local_checker
# A failing helper earlier on PATH must not mask a working installed one.
# The activation path must also survive shell quoting literally.
fallback="$local_root/user/installs/node/it's \$(false) [ok]/bin"
mkdir -p "$fallback"
mv "$local_root/path/node" "$fallback/node"
printf '#!/bin/sh\nexit 1\n' >"$local_root/path/node"
chmod +x "$local_root/path/node"
check_local_checker
# A successful exit from a different program named node is insufficient.
printf '#!/bin/sh\necho unrelated\n' >"$local_root/path/node"
check_local_checker
grep -Fq "it's " "$scratch/one.tsv" || fail 'accepted invalid Node version output'
mv "$fallback/node" "$local_root/path/node"

# The Java runner checks JAVA_HOME against javac before caching a JAR.
# Expose the JDK through a directory of links, as with system alternatives.
jdk="$local_root/selected jdk"
mkdir -p "$jdk/bin" "$jdk/lib" "$local_root/links" "$scratch/java-cases/installed/workdir"
: >"$jdk/release"
: >"$jdk/lib/modules"
for tool in javac java jar; do
  printf '#!/bin/sh\nprintf "%%s\\n" "%s 21.0.1"\n' "$tool" >"$jdk/bin/$tool"
  chmod +x "$jdk/bin/$tool"
  ln -s "$jdk/bin/$tool" "$local_root/links/$tool"
done
cat >"$local_root/path/mvn" <<'EOF'
#!/bin/sh
set -eu
test -x "$JAVA_HOME/bin/javac"
printf 'Maven 3\n'
EOF
chmod +x "$local_root/path/mvn"
PATH="$local_root/links:$local_root/path" HOME="$local_root" MISE_DATA_DIR="$local_root/user" \
    KIO_GENERAL_MISE_DATA_DIR="$local_root/general" KIO_TOOLCHAINS_ROOT="$local_root/private" \
    "$python" "$scratch/ci/infra/baseline-local.py" java >"$scratch/jdk.tsv" <<'EOF'
java v21 lower upper compiler 21 -
EOF
printf 'pkg example;\nbuild {\n  target java {\n    out "out/java";\n    baseline v21;\n  };\n}\n' >"$scratch/java-cases/installed/workdir/example.pkg.kio"
cat >"$scratch/java-cases/installed/run.sh" <<'EOF'
#!/bin/sh
set -eu
cd "${JAVA_HOME:?missing selected JDK}"
pwd -P
EOF
(cd "$jdk" && pwd -P) >"$scratch/java-cases/installed/expected.stdout"
printf '0\n' >"$scratch/java-cases/installed/expected.exit"
: >"$scratch/java-cases/installed/expected.stderr.ignore"
JAVA_HOME="$scratch/unrelated" KIO_CI_TOOLCHAIN_PROBE="$scratch/jdk.tsv" \
  sh "$scratch/ci/run-tests.sh" --baseline-environments --impl-version=any \
    --cases-dir="$scratch/java-cases" --cache-base="$scratch/cache" --jobs=1 \
    "--impl-def=name=kio@java,kio=$scratch/bin/kio,runner=$scratch/bin/runner,target=java" >"$scratch/jdk.log" 2>&1 || {
  cat "$scratch/jdk.log" >&2; fail 'worker did not select the discovered JDK'
}
# The owned GHCup installation isolates each Cabal version. It does not
# put a global cabal executable next to ghc.
ghc_bin=$local_root/private/ghcup/.ghcup/ghc/9.10.3/bin
cabal_bin=$local_root/private/ghcup/cabal/3.16.1.0
mkdir -p "$ghc_bin" "$cabal_bin"
for command in "$ghc_bin/ghc" "$ghc_bin/ghc-pkg" "$cabal_bin/cabal"; do
  printf '#!/bin/sh\nprintf "9.10.3\\n"\n' >"$command"
  chmod +x "$command"
done
PATH="$local_root/path" HOME="$local_root" KIO_TOOLCHAINS_ROOT="$local_root/private" \
    "$python" "$scratch/ci/infra/baseline-local.py" haskell >"$scratch/ghcup.tsv" <<'EOF'
haskell ghc9_10 lower upper compiler 9.10 -
EOF
grep -q 'local-9[.]10[.]3-.*ready' "$scratch/ghcup.tsv" || fail 'owned Cabal absent from local GHC environment'

# Observe actual executions as well as the plan. Each checker must run once.
: >"$scratch/checker.calls"
run_fixture --impl-version=both '^ordinary$' >"$scratch/both.log" 2>&1 || {
  cat "$scratch/both.log" >&2; fail 'both checker versions failed'
}
printf '%s\n' development typescript5_0 >"$scratch/expected-checkers"
LC_ALL=C sort "$scratch/checker.calls" >"$scratch/executed-checkers"
diff -u "$scratch/expected-checkers" "$scratch/executed-checkers" || fail 'wrong checker executions'
if run_fixture --impl-version=both --toolchain-environment=development >"$scratch/conflict.log" 2>&1; then
  fail 'accepted conflicting version policy and exact witness'
fi
: >"$scratch/checker.calls"
(FIXTURE_MISSING=typescript5_0 run_fixture --impl-version=sample '^ordinary$') >"$scratch/partial.log" 2>&1 || {
  cat "$scratch/partial.log" >&2; fail 'partial version draw failed'
}
[ "$(cat "$scratch/checker.calls")" = development ] || fail 'available checker was not used'
grep -q 'ts/typescript5_0' "$scratch/partial.log" || fail 'missing version was not reported'
if (FIXTURE_MISSING=typescript5_0 run_fixture --all-impls --impl-version=sample '^ordinary$') >"$scratch/strict-sample.log" 2>&1; then
  fail 'direct strict sample accepted an incomplete pinned pool'
fi
grep -q 'required test version unavailable' "$scratch/strict-sample.log" || fail 'strict sample did not diagnose missing pin'
if (FIXTURE_MISSING=typescript5_0 run_fixture --impl-version=lower '^ordinary$') >"$scratch/strict.log" 2>&1; then
  fail 'missing minimum silently replaced'
fi
mkdir -p "$scratch/cases/workdir-link" "$scratch/root-source"
cp "$scratch/cases/ordinary/workdir/example.pkg.kio" "$scratch/root-source/example.pkg.kio"
cp "$scratch/cases/ordinary/workdir/materialized.kio" "$scratch/root-source/materialized.kio"
ln -s ../../root-source "$scratch/cases/workdir-link/workdir"
: >"$scratch/cases/workdir-link/run.test-only"
: >"$scratch/cases/workdir-link/expected.stdout"
: >"$scratch/cases/workdir-link/expected.stderr"
printf '0\n' >"$scratch/cases/workdir-link/expected.exit"
before_rewrites=$(wc -l <"$scratch/rewrite.calls" | tr -d ' ')
if ! run_fixture '^workdir-link$' >"$scratch/workdir-link.log" 2>&1; then
  cat "$scratch/workdir-link.log" >&2; fail 'directory-symlink workdir fixture failed'
fi
[ "$(wc -l <"$scratch/rewrite.calls" | tr -d ' ')" = "$before_rewrites" ] || \
  fail 'directory-symlink workdir entered baseline rewriting'
grep -q 'baseline=source-preserved' "$scratch/workdir-link.log" || \
  fail 'directory-symlink workdir lost its source-preserved policy'
grep -q 'baseline latest' "$scratch/root-source/example.pkg.kio" || \
  fail 'directory-symlink workdir source selector changed'
printf 'baseline-environments-selftest: ok\n'
