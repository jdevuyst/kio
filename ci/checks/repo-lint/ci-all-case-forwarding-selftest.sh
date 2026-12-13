#!/bin/sh
#
# Prove ci/all.sh keeps global case coverage and per-corpus overrides on
# separate axes when it forwards arguments to discovered corpus jobs. The
# fixture runs only fake jobs; no compiler or corpus command is invoked.
#
# POSIX sh only.

set -eu

# A parent ci/all.sh exports live scheduler state. This fixture owns an
# isolated fake Git-common directory and must not inherit the parent's state
# or compiler wrappers.
unset \
  KIO_CI_SCHEDULE \
  KIO_CI_SCHEDULE_DIR \
  KIO_CI_SCHEDULE_HELD \
  KIO_CI_SCHEDULE_JOBS \
  KIO_CI_SCHEDULE_COMPILER_JOBS \
  KIO_CI_SCHEDULER_BIN \
  KIO_CI_SERIALIZE_CARGO \
  RUSTC_WRAPPER \
  RUSTC_WORKSPACE_WRAPPER \
  CARGO_BUILD_RUSTC_WRAPPER \
  CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER \
  KIO_TEST_RUNNER_COMPILER_WRAPPER

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
ALL_SH=$REPO_ROOT/ci/all.sh
CPU_SUM=$REPO_ROOT/ci/infra/ci-time-cpu-sum.sh
WORKFLOW=$REPO_ROOT/.github/workflows/ci.yml

scratch_parent=${TMPDIR:-"$REPO_ROOT/target"}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "${scratch_parent%/}/ci-all-case-forwarding-selftest.XXXXXX") || {
  printf 'ci-all-case-forwarding-selftest: cannot create scratch directory\n' >&2
  exit 2
}
trap 'rm -rf "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP

directory_has_entry() {
  dhe_dir=$1
  for dhe_entry in "$dhe_dir"/* "$dhe_dir"/.[!.]* "$dhe_dir"/..?*; do
    if [ -f "$dhe_entry" ] || [ -d "$dhe_entry" ] || [ -L "$dhe_entry" ]; then
      return 0
    fi
  done
  return 1
}

fixture=$scratch/repo
mkdir -p \
  "$fixture/ci/infra" \
  "$fixture/ci/checks/orchestrators" \
  "$fixture/ci/checks/orchestrators/lib" \
  "$fixture/ci/checks/orchestrators/case-coverage/dyn-load-prime" \
  "$fixture/ci/checks/repo-lint" \
  "$fixture/ci/checks/hygiene" \
  "$fixture/git-common" \
  "$fixture/bin" \
  "$scratch/tmp"
cp "$ALL_SH" "$fixture/ci/all.sh"
cp "$CPU_SUM" "$fixture/ci/infra/ci-time-cpu-sum.sh"
cp "$REPO_ROOT/ci/infra/"baseline-* "$REPO_ROOT/ci/infra/python.sh" "$fixture/ci/infra/"
cat >"$fixture/ci/infra/baseline-local.py" <<'PY'
import os
import sys

missing = os.environ.get("KIO_TEST_MISSING", "").split(",")
for row in sys.stdin:
    language, baseline, _, upper, *_ = row.split()
    if language in sys.argv[1].split(","):
        state = "missing" if "all" in missing or language + "/" + upper in missing else "ready"
        print(language, "local-test", "local", state, baseline, "/test", "/test", sep="\t")
PY
sh "$REPO_ROOT/ci/impl-toolchain.sh" impls >"$fixture/ci/hosts"
cat >"$fixture/ci/impl-toolchain.sh" <<'EOF'
#!/bin/sh
set -eu
case "$1" in
  impls) cat "$(dirname "$0")/hosts" ;;
  toolchain-verify)
    [ "$3" = --environment ] || exit 97
    case ",${KIO_TEST_MISSING:-}," in
      *,all,*|*,"$2/$4",*) exit 2 ;;
    esac ;;
  *) exit 97 ;;
esac
EOF
cp "$REPO_ROOT/ci/checks/orchestrators/lib/common.sh" \
  "$REPO_ROOT/ci/checks/orchestrators/lib/coverage-policy.sh" \
  "$REPO_ROOT/ci/checks/orchestrators/lib/orchestrator-registry.tsv" \
  "$REPO_ROOT/ci/checks/orchestrators/lib/verification-scopes.tsv" \
  "$REPO_ROOT/ci/checks/orchestrators/lib/named-sets.tsv" \
  "$fixture/ci/checks/orchestrators/lib/"
cp "$REPO_ROOT/ci/checks/orchestrators/case-coverage/dyn-load-prime/smoke.cases" \
  "$fixture/ci/checks/orchestrators/case-coverage/dyn-load-prime/"
# Redirect only the copied script's absolute time command. Both the capability
# probe and timed worker keep ci/all.sh's exact argv and branch structure.
# shellcheck disable=SC2016 # KIO_TEST_TIME expands in the copied script.
sed 's|/usr/bin/time|"$KIO_TEST_TIME"|g' \
  "$fixture/ci/all.sh" >"$fixture/ci/all-controlled-time.sh"

cat >"$fixture/ci/infra/sccache.sh" <<'EOF'
kio_configure_sccache_environment() {
  :
}
kio_ensure_sccache_ready() {
  :
}
EOF

cat >"$fixture/fake-corpus-job.sh" <<'EOF'
#!/bin/sh
set -eu
name=${0##*/}
name=${name%.sh}
if [ "$name" = golden-tests ]; then
  # Simulate an interrupted orchestrator that could not run its exit trap.
  REPO_ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/../../.." && pwd)
  . "$REPO_ROOT/ci/checks/orchestrators/lib/common.sh"
  init_orchestrator_tmp golden-tests
  touch "$ORCHESTRATOR_TMP/unfinished"
  printf '%s\n' "$ORCHESTRATOR_TMP" >"$KIO_TEST_ARG_DIR/fixture-path"
fi
if [ -n "${KIO_CI_TOOLCHAIN_PROBE:-}" ]; then
  cat "$KIO_CI_TOOLCHAIN_PROBE" >"$KIO_TEST_ARG_DIR/$name.probe"
fi
: >"$KIO_TEST_ARG_DIR/$name.args"
for job_arg in "$@"; do
  printf '%s\n' "$job_arg" >>"$KIO_TEST_ARG_DIR/$name.args"
done
if [ "${KIO_DEBUG_SAMPLE_IMPL_SEED+x}" = x ]; then
  printf '%s\n' "$KIO_DEBUG_SAMPLE_IMPL_SEED" \
    >"$KIO_TEST_ARG_DIR/$name.impl-seed"
  printf '%s\n' "${KIO_DEBUG_SAMPLE_IMPL_SCOPE:-}" \
    >"$KIO_TEST_ARG_DIR/$name.impl-scope"
fi
EOF

awk -F '\t' 'NR > 1 { print $1 }' \
  "$REPO_ROOT/ci/checks/orchestrators/lib/orchestrator-registry.tsv" |
while IFS= read -r owner; do
  cp "$fixture/fake-corpus-job.sh" "$fixture/ci/checks/orchestrators/$owner"
done

cat >"$fixture/ci/schedule.sh" <<'EOF'
#!/bin/sh
set -eu
script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
scheduler_bin=${KIO_TEST_SCHEDULER_BIN:-$script_dir/../bin/fake-scheduler}
schedule_dir=${KIO_TEST_SCHEDULE_DIR:-$script_dir/../git-common/kio-ci-schedule}
[ -z "${KIO_TEST_SCHEDULE_CALLS:-}" ] ||
  printf '%s\n' "${1:-}" >>"$KIO_TEST_SCHEDULE_CALLS"
case "${1:-}" in
  --prepare) printf '%s\n' "$scheduler_bin" ;;
  --self-test) : ;;
  --supervise)
    [ "$2" = --drained-marker ] && [ "$4" = --cancel-file ] && [ "$6" = -- ] || exit 97
    marker=$3
    root=${marker%/logs/*}
    [ "$5" = "$root/cancel" ] && [ ! -e "$5" ] || exit 97
    shift 6
    task_exit=0
    "$@" || task_exit=$?
    : >"$marker"
    exit "$task_exit"
    ;;
  --readiness)
    [ "${2:-}" = -- ] && [ "$#" -gt 2 ] || exit 97
    ;;
  --available-parallelism) printf '4\n' ;;
  --state-dir)
    mkdir -p "$schedule_dir"
    printf '%s\n' "$schedule_dir"
    ;;
  *) exit 97 ;;
esac
EOF

cat >"$fixture/bin/fake-scheduler" <<'EOF'
#!/bin/sh
exit 98
EOF

cat >"$fixture/bin/gnu-time" <<'EOF'
#!/bin/sh
set -eu
if [ "$#" -eq 3 ] && [ "$1" = -f ] && [ -z "$2" ] && [ "$3" = true ]; then
  exit 0
fi
[ "${1:-}" = -o ] || exit 2
out=$2
shift 2
[ "${1:-}" = -f ] || exit 2
[ "$2" = 'KIO_CI_CPU %U %S' ] || exit 2
shift 2
set +e
"$@"
status=$?
set -e
printf 'KIO_CI_CPU 1.00 0.50\n' >"$out"
exit "$status"
EOF

cat >"$fixture/bin/non-gnu-time" <<'EOF'
#!/bin/sh
set -eu
[ "$#" -eq 3 ] && [ "$1" = -f ] && [ -z "$2" ] && [ "$3" = true ] || exit 2
exit 1
EOF

chmod +x \
  "$fixture/fake-corpus-job.sh" \
  "$fixture/ci/schedule.sh" \
  "$fixture/bin/fake-scheduler" \
  "$fixture/bin/gnu-time" \
  "$fixture/bin/non-gnu-time"

# The fixture creates one job per registered orchestrator. Five of those jobs
# take only ordinary implementations and are skipped for a fixed-only selector.
registered_tasks=$(awk 'END { print NR - 1 }' "$fixture/ci/checks/orchestrators/lib/orchestrator-registry.tsv")
fixed_only_tasks=$((registered_tasks - 5))

gnu_cpu_summary_valid() {
  gcv_log=$1
  gcv_tasks=$2
  gcv_cpu=$(LC_ALL=C awk -v tasks="$gcv_tasks" 'BEGIN { printf "%.1f", tasks * 1.5 }')
  gcv_headers=$(grep -Ec '^========== .* \([0-9]+s wall, [0-9]+\.[0-9]s cpu, [0-9]+→[0-9]+\) ==========$' \
    "$gcv_log" || true)
  [ "$gcv_headers" -eq "$gcv_tasks" ] &&
    grep -Eq '^total wall: [0-9]+s   total cpu: [0-9]+[.][0-9]s$' "$gcv_log" &&
    grep -Fq "total cpu: ${gcv_cpu}s" "$gcv_log"
}

run_all() {
  ra_label=$1
  ra_time=$2
  ra_tasks=$3
  shift 3
  ra_version=any
  ra_sample=0
  for ra_arg in "$@"; do
    case "$ra_arg" in
      --impl-version=*) ra_version=${ra_arg#*=} ;;
      --sample-impls) ra_sample=1 ;;
    esac
  done
  ra_capability=non-gnu
  if "$ra_time" -f '' true >/dev/null 2>&1; then
    ra_capability=gnu
  fi
  LAST_ARG_DIR=$scratch/args-$ra_label
  LAST_SCHEDULE_CALLS=$scratch/schedule-$ra_label.calls
  ra_log=$scratch/$ra_label.log
  mkdir "$LAST_ARG_DIR"
  : >"$LAST_SCHEDULE_CALLS"
  if [ "${KIO_TEST_ALL_DEBUG_SAMPLE_IMPL_SEED+x}" = x ]; then
    KIO_DEBUG_SAMPLE_IMPL_SEED=$KIO_TEST_ALL_DEBUG_SAMPLE_IMPL_SEED
    export KIO_DEBUG_SAMPLE_IMPL_SEED
  else
    unset KIO_DEBUG_SAMPLE_IMPL_SEED
  fi
  unset KIO_DEBUG_SAMPLE_IMPL_SCOPE
  if ! PATH="$fixture/bin:$PATH" \
    TMPDIR="$scratch/tmp" \
    KIO_TEST_ARG_DIR="$LAST_ARG_DIR" \
    KIO_TEST_SCHEDULER_BIN="$fixture/bin/fake-scheduler" \
    KIO_TEST_SCHEDULE_DIR="$fixture/git-common/kio-ci-schedule" \
    KIO_TEST_SCHEDULE_CALLS="$LAST_SCHEDULE_CALLS" \
    KIO_TEST_TIME="$ra_time" \
    sh "$fixture/ci/all-controlled-time.sh" "$@" >"$ra_log" 2>&1; then
    cat "$ra_log" >&2
    printf 'ci-all-case-forwarding-selftest: %s fixture failed\n' \
      "$ra_label" >&2
    exit 1
  fi
  if [ -f "$LAST_ARG_DIR/golden-tests.args" ]; then
    IFS= read -r orphan <"$LAST_ARG_DIR/fixture-path"
    if [ -z "$orphan" ] || [ -e "$orphan" ]; then
      echo "ci-all-case-forwarding-selftest: drained task left scratch at $orphan" >&2
      exit 1
    fi
  fi
  if [ "$(grep -Fxc -- --prepare "$LAST_SCHEDULE_CALLS" || :)" -ne 1 ]; then
    cat "$LAST_SCHEDULE_CALLS" >&2
    printf 'ci-all-case-forwarding-selftest: %s did not prepare the scheduler exactly once\n' \
      "$ra_label" >&2
    exit 1
  fi
  if [ "$(grep -Fxc -- --supervise "$LAST_SCHEDULE_CALLS" || :)" -ne "$ra_tasks" ]; then
    printf 'ci-all-case-forwarding-selftest: %s requires one supervisor per task\n' "$ra_label" >&2
    exit 1
  fi
  if ! grep -Eq ': DONE pass( |$)' "$ra_log"; then
    cat "$ra_log" >&2
    printf 'ci-all-case-forwarding-selftest: %s lacked a passing terminal verdict\n' \
      "$ra_label" >&2
    exit 1
  fi
  case "$ra_capability" in
    gnu)
      if ! gnu_cpu_summary_valid "$ra_log" "$ra_tasks"; then
        cat "$ra_log" >&2
        printf 'ci-all-case-forwarding-selftest: %s GNU CPU summary is invalid\n' \
          "$ra_label" >&2
        exit 1
      fi
      ;;
    non-gnu)
      ra_headers=$(grep -Ec '^========== .* \([0-9]+s wall, -s cpu, [0-9]+→[0-9]+\) ==========$' \
        "$ra_log" || true)
      total_re='^total wall: [0-9]+s$'
      if [ "$ra_headers" -ne "$ra_tasks" ] ||
         ! grep -Eq "$total_re" "$ra_log" ||
         grep -Fq 'total cpu:' "$ra_log"; then
        cat "$ra_log" >&2
        printf 'ci-all-case-forwarding-selftest: %s non-GNU CPU summary is invalid\n' \
          "$ra_label" >&2
        exit 1
      fi
      ;;
  esac
}

assert_args() {
  aa_file=$1
  shift
  aa_expected=$scratch/expected.args
  : >"$aa_expected"
  for aa_arg in "$@"; do
    printf '%s\n' "$aa_arg" >>"$aa_expected"
  done
  case "$aa_file" in
    "$LAST_ARG_DIR/"*-tests.args)
      printf '%s\n' "--impl-version=$ra_version" >>"$aa_expected"
      if { [ "$ra_sample" = 1 ] || [ "$ra_version" = sample ] || [ "$ra_version" = any ]; } && [ -z "${KIO_TEST_ALL_DEBUG_SAMPLE_IMPL_SEED:-}" ]; then
        aa_impl_seed=$(sed -n 's/^sample-impl: seed = \([0-9]*\);.*/\1/p' "$ra_log")
        [ -n "$aa_impl_seed" ] || { printf 'missing version or backend replay seed\n' >&2; exit 1; }
        printf '%s\n' -- "--impl-seed=$aa_impl_seed" >>"$aa_expected"
      fi
      ;;
  esac
  if [ ! -f "$aa_file" ] || ! diff -u "$aa_expected" "$aa_file"; then
    printf 'ci-all-case-forwarding-selftest: wrong forwarded argv in %s\n' \
      "$aa_file" >&2
    exit 1
  fi
}

# Pin the actual hosted-gate branch as one exact block, so unrelated mentions
# elsewhere in the workflow cannot make a missing sampled flag look green.
workflow_run_body() {
  awk -v step_name="$1" '
    $0 == "      - name: " step_name { step=1; next }
    step && /^        run: \|$/ { body=1; next }
    body && /^          / { sub(/^          /, ""); print; next }
    body { exit }
  ' "$WORKFLOW"
}
workflow_run_body 'Run CI suite with selected coverage' \
  >"$scratch/actual.workflow-coverage"
cat >"$scratch/expected.workflow-coverage" <<'EOF'
set -eu
set -- --all-impls --impl-version=sample
if [ "$IMPLS" = sampled ]; then
  set -- "$@" --sample-impls
fi
if [ -n "$CASE_SEED" ]; then
  set -- "$@" "--case-seed=$CASE_SEED"
fi
if [ "$CASE_COVERAGE" = full ]; then
  sh ci/all.sh "$@" --all-cases
else
  sh ci/all.sh "$@" --sample-cases \
    --impl-verification=dyn-load-prime \
    --case-coverage=dyn-load-prime:10
fi
EOF
if ! diff -u "$scratch/expected.workflow-coverage" \
    "$scratch/actual.workflow-coverage"; then
  printf 'ci-all-case-forwarding-selftest: GitHub case-coverage commands drifted\n' >&2
  exit 1
fi

# Drive the workflow's real implementation and case decisions before feeding
# its argv through the real aggregate dispatcher and fake corpus jobs.
workflow_fixture=$scratch/workflow
mkdir -p "$workflow_fixture/ci"
cp "$REPO_ROOT/ci/impl-toolchain.sh" "$workflow_fixture/ci/"
awk '
  /^        id: impls$/ { step = 1; next }
  step && /^        run: \|$/ { body = 1; next }
  body && /^          / { sub(/^          /, ""); print; next }
  body { exit }
' "$WORKFLOW" >"$scratch/workflow-impls.sh"
cat >"$workflow_fixture/ci/all.sh" <<'EOF'
#!/bin/sh
printf '%s\n' "$@" >"$KIO_TEST_WORKFLOW_ARGS"
EOF
workflow_default=$(awk '
  /^      implementation_coverage:$/ { input = 1; next }
  input && /^        default:/ { print $2; exit }
' "$WORKFLOW")
if [ "$workflow_default" != sampled ]; then
  printf 'ci-all-case-forwarding-selftest: hosted implementation default must be sampled\n' >&2
  exit 1
fi
# shellcheck disable=SC2016 # Match the workflow expression literally.
grep -Fq "IMPLEMENTATION_COVERAGE: \${{ inputs.implementation_coverage || 'sampled' }}" "$WORKFLOW"

for workflow_impl_policy in "$workflow_default" full; do
  : >"$scratch/workflow.outputs"
  (
    cd "$workflow_fixture"
    IMPLEMENTATION_COVERAGE="$workflow_impl_policy" \
      GITHUB_RUN_ID=2 GITHUB_RUN_ATTEMPT=1 \
      GITHUB_OUTPUT="$scratch/workflow.outputs" \
      sh -eu "$scratch/workflow-impls.sh" >"$scratch/workflow-selection.log"
  )
  workflow_impls=$(sed -n 's/^impls=//p' "$scratch/workflow.outputs")
  workflow_tools=$(sed -n 's/^tool_impls=//p' "$scratch/workflow.outputs")
  expected_impls=$workflow_impl_policy
  if [ "$workflow_impls" != "$expected_impls" ] ||
     [ "$workflow_tools" != "$(sh "$REPO_ROOT/ci/impl-toolchain.sh" impls)" ]; then
    cat "$scratch/workflow.outputs" >&2
    printf 'ci-all-case-forwarding-selftest: wrong hosted implementation mode or incomplete tool pool\n' >&2
    exit 1
  fi
  for workflow_case_policy in sampled full; do
    (
      cd "$workflow_fixture"
      IMPLS="$workflow_impls" CASE_COVERAGE="$workflow_case_policy" CASE_SEED='' \
        KIO_TEST_WORKFLOW_ARGS="$scratch/workflow.args" \
        sh -eu "$scratch/actual.workflow-coverage"
    )
    set --
    while IFS= read -r workflow_arg; do set -- "$@" "$workflow_arg"; done <"$scratch/workflow.args"
    run_all "workflow-$workflow_impl_policy-$workflow_case_policy" \
      "$fixture/bin/gnu-time" "$registered_tasks" "$@" --case-seed=fixed \
      --jobs=1 --compiler-jobs=1 --no-live
    case_flag=--sample-cases
    [ "$workflow_case_policy" != full ] || case_flag=--all-cases
    set -- --all-impls
    [ "$workflow_impl_policy" = full ] || set -- "$@" --sample-impls
    assert_args "$LAST_ARG_DIR/generative-tests.args" "$@"
    set -- "$@" "$case_flag" --case-seed=fixed
    for owner in emissions poc castle contrib; do
      assert_args "$LAST_ARG_DIR/$owner-tests.args" "$@"
    done
    [ "$workflow_case_policy" != sampled ] ||
      set -- "$@" --case-coverage=dyn-load-prime:10
    assert_args "$LAST_ARG_DIR/golden-tests.args" "$@"
  done
done

# Execute the portability step's real shell body with fake Cargo and harness
# entry points. This checks the shared macOS/Windows case policy without
# compiling a package or walking the golden corpus.
# Some mktemp implementations choose a system directory for bare -d
# even when TMPDIR is set. Confine the workflow fixture to its own tree.
cat >"$scratch/workflow-portability.sh" <<'EOF'
mktemp() {
  [ "$#" -eq 1 ] && [ "$1" = -d ] || exit 97
  command mktemp -d "$TMPDIR/tmp.XXXXXXXXXX"
}
EOF
workflow_run_body 'Golden compile checks — test + build, no run' \
  >>"$scratch/workflow-portability.sh"
awk '
  /^      - name: Golden compile checks / { step = 1; next }
  step && /^        run: \|$/ { exit }
  step && /^          CASE_(COVERAGE|SEED):/ { print }
' "$WORKFLOW" >"$scratch/actual.portability-env"
cat >"$scratch/expected.portability-env" <<'EOF'
          CASE_COVERAGE: ${{ inputs.case_coverage || 'sampled' }}
          CASE_SEED: ${{ inputs.case_seed }}
EOF
if ! diff -u "$scratch/expected.portability-env" \
    "$scratch/actual.portability-env"; then
  printf 'ci-all-case-forwarding-selftest: portability case default drifted\n' >&2
  exit 1
fi

cat >"$workflow_fixture/ci/cargo.sh" <<'EOF'
#!/bin/sh
printf 'call\n' >>"$KIO_TEST_PORTABILITY_CARGO_CALLS"
EOF
cat >"$workflow_fixture/ci/run-tests.sh" <<'EOF'
#!/bin/sh
printf 'call\n' >>"$KIO_TEST_PORTABILITY_HARNESS_CALLS"
printf '%s\n' "$@" >"$KIO_TEST_PORTABILITY_ARGS"
EOF
for portability_policy in sampled full invalid; do
  : >"$scratch/portability.cargo-calls"
  : >"$scratch/portability.harness-calls"
  : >"$scratch/portability.args"
  if (
    cd "$workflow_fixture"
    CASE_COVERAGE="$portability_policy" CASE_SEED='' TMPDIR="$scratch/tmp" \
      KIO_TEST_PORTABILITY_CARGO_CALLS="$scratch/portability.cargo-calls" \
      KIO_TEST_PORTABILITY_HARNESS_CALLS="$scratch/portability.harness-calls" \
      KIO_TEST_PORTABILITY_ARGS="$scratch/portability.args" \
      sh -eu "$scratch/workflow-portability.sh"
  ) >"$scratch/portability.log" 2>&1; then
    portability_status=0
  else
    portability_status=$?
  fi
  if [ "$portability_policy" = invalid ]; then
    if [ "$portability_status" != 2 ] ||
       [ -s "$scratch/portability.cargo-calls" ] ||
       [ -s "$scratch/portability.harness-calls" ]; then
      printf 'ci-all-case-forwarding-selftest: invalid portability policy reached a command\n' >&2
      exit 1
    fi
    continue
  fi
  if [ "$portability_status" != 0 ] ||
     [ "$(wc -l <"$scratch/portability.cargo-calls")" -ne 1 ] ||
     [ "$(wc -l <"$scratch/portability.harness-calls")" -ne 1 ]; then
    printf 'ci-all-case-forwarding-selftest: portability step did not run exactly once\n' >&2
    cat "$scratch/portability.log" >&2
    exit 1
  fi
  portability_cache=$(sed -n 's/^--cache-base=//p' "$scratch/portability.args")
  case "$portability_cache" in
    "$scratch"/tmp/tmp.*/cache) ;;
    *) printf 'ci-all-case-forwarding-selftest: portability cache path drifted\n' >&2; exit 1 ;;
  esac
  sed 's|^--cache-base=.*|--cache-base=<work>/cache|' \
    "$scratch/portability.args" >"$scratch/portability.normalized.args"
  portability_count=100
  [ "$portability_policy" != full ] || portability_count=all
  assert_args "$scratch/portability.normalized.args" \
    --cases-dir=test-data/goldens/00_success \
    '--cache-base=<work>/cache' \
    "--impl-def=name=kio,kio=$workflow_fixture/kio-rs/target/debug/kio,runner=SKIP,target=js" \
    "--sample-cases=$portability_count" --keep-cache
done

workflow_seed_default=$(awk '
  /^      case_seed:$/ { input=1; next }
  input && /^        default:/ { print $2; exit }
' "$WORKFLOW")
[ "$workflow_seed_default" = "''" ] || {
  printf 'ci-all-case-forwarding-selftest: replay seed must default to blank\n' >&2
  exit 1
}
# shellcheck disable=SC2016 # Match the workflow expression literally.
[ "$(grep -Fc 'CASE_SEED: ${{ inputs.case_seed }}' "$WORKFLOW")" -eq 3 ] || {
  printf 'ci-all-case-forwarding-selftest: replay seed must reach all three harness steps\n' >&2
  exit 1
}
mkdir -p "$workflow_fixture/ci/checks/orchestrators"
cat >"$workflow_fixture/ci/checks/orchestrators/castle-tests.sh" <<'EOF'
#!/bin/sh
printf '%s\n' "$@" >"$KIO_TEST_WORKFLOW_ARGS"
EOF
workflow_run_body 'Castle sample' >"$scratch/workflow-castles.sh"
# shellcheck disable=SC2016 # Command-substitution text must remain literal seed data.
for workflow_seed in '' 'replay seed *; $(exit 97)'; do
  for replay_policy in sampled full; do
    (
      cd "$workflow_fixture"
      IMPLS=sampled CASE_COVERAGE="$replay_policy" CASE_SEED="$workflow_seed" \
        KIO_TEST_WORKFLOW_ARGS="$scratch/replay-linux.args" \
        sh -eu "$scratch/actual.workflow-coverage"
    )
    set -- --all-impls --impl-version=sample --sample-impls
    [ -z "$workflow_seed" ] || set -- "$@" "--case-seed=$workflow_seed"
    if [ "$replay_policy" = full ]; then
      set -- "$@" --all-cases
    else
      set -- "$@" --sample-cases --impl-verification=dyn-load-prime --case-coverage=dyn-load-prime:10
    fi
    assert_args "$scratch/replay-linux.args" "$@"
    (
      cd "$workflow_fixture"
      CASE_COVERAGE="$replay_policy" CASE_SEED="$workflow_seed" TMPDIR="$scratch/tmp" \
        KIO_TEST_PORTABILITY_CARGO_CALLS="$scratch/portability.cargo-calls" \
        KIO_TEST_PORTABILITY_HARNESS_CALLS="$scratch/portability.harness-calls" \
        KIO_TEST_PORTABILITY_ARGS="$scratch/replay-portability.args" \
        sh -eu "$scratch/workflow-portability.sh"
    )
    sed 's|^--cache-base=.*|--cache-base=<work>/cache|' \
      "$scratch/replay-portability.args" >"$scratch/replay-portability.normalized.args"
    replay_count=100
    [ "$replay_policy" != full ] || replay_count=all
    set -- --cases-dir=test-data/goldens/00_success \
      '--cache-base=<work>/cache' \
      "--impl-def=name=kio,kio=$workflow_fixture/kio-rs/target/debug/kio,runner=SKIP,target=js" \
      "--sample-cases=$replay_count" --keep-cache
    [ -z "$workflow_seed" ] || set -- "$@" "--case-seed=$workflow_seed"
    assert_args "$scratch/replay-portability.normalized.args" "$@"
  done
  (
    cd "$workflow_fixture"
    CASE_SEED="$workflow_seed" KIO_TEST_WORKFLOW_ARGS="$scratch/replay-castles.args" \
      sh -eu "$scratch/workflow-castles.sh"
  )
  set -- --impls=kio@js,kio@ts,kio@rust,kio@swift --impl-version=upper --case-count=5
  [ -z "$workflow_seed" ] || set -- "$@" "--case-seed=$workflow_seed"
  assert_args "$scratch/replay-castles.args" "$@"
done

run_all github-sampled "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js --sample-cases --impl-verification=dyn-load-prime \
  --case-coverage=dyn-load-prime:10 --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --impls=kio@js,dyn-load-prime@kio-prime --sample-cases \
  --case-seed=fixed --case-coverage=dyn-load-prime:10
for corpus in emissions poc castle contrib; do
  assert_args "$LAST_ARG_DIR/$corpus-tests.args" \
    --impls=kio@js --sample-cases --case-seed=fixed
done
assert_args "$LAST_ARG_DIR/generative-tests.args" --impls=kio@js
# A complete null-root owner remains a normal aggregate task but receives no
# implementation, case, verification, or seed arguments.
assert_args "$LAST_ARG_DIR/builtin-docs.args"

# Registry and routing scratch falls back to the fixture's ignored target
# directory, not the caller's current directory, when TMPDIR is absent.
arbitrary_arg_dir=$scratch/args-arbitrary-cwd
arbitrary_logs=$scratch/logs-arbitrary-cwd
arbitrary_log=$scratch/arbitrary-cwd.log
mkdir "$arbitrary_arg_dir"
if ! (
  unset TMPDIR
  cd /
  PATH="$fixture/bin:$PATH" \
    KIO_TEST_ARG_DIR="$arbitrary_arg_dir" \
    KIO_TEST_TIME="$fixture/bin/gnu-time" \
    sh "$fixture/ci/all-controlled-time.sh" \
      --impls=kio@js --sample-cases --case-seed=fixed \
      --jobs=1 --compiler-jobs=1 --no-live \
      --impl-version=upper "--keep-logs=$arbitrary_logs"
) >"$arbitrary_log" 2>&1; then
  cat "$arbitrary_log" >&2
  printf 'ci-all-case-forwarding-selftest: arbitrary-CWD fixture failed\n' >&2
  exit 1
fi
if ! grep -Eq ': DONE pass( |$)' "$arbitrary_log" ||
   directory_has_entry "$fixture/target"; then
  cat "$arbitrary_log" >&2
  printf 'ci-all-case-forwarding-selftest: arbitrary-CWD scratch leaked or lacked a passing verdict\n' >&2
  exit 1
fi
assert_args "$arbitrary_arg_dir/golden-tests.args" \
  --impls=kio@js --sample-cases --case-seed=fixed --impl-version=upper

# Mutate the copied aggregate helper to read only the first CPU record. The
# broad wrapper still completes, but the expected aggregate over all jobs
# must go red at 1.5 seconds; restoring the helper must restore the oracle.
cpu_sum_canonical=$scratch/ci-time-cpu-sum.canonical
cp "$fixture/ci/infra/ci-time-cpu-sum.sh" "$cpu_sum_canonical"
# shellcheck disable=SC2016 # Mutate the copied script's literal "$@" to "$1".
sed 's/"$@"/"$1"/' "$cpu_sum_canonical" \
  >"$fixture/ci/infra/ci-time-cpu-sum.sh"
mutant_arg_dir=$scratch/args-cpu-single-file-mutant
mutant_log=$scratch/cpu-single-file-mutant.log
mkdir "$mutant_arg_dir"
if ! PATH="$fixture/bin:$PATH" \
  TMPDIR="$scratch/tmp" \
  KIO_TEST_ARG_DIR="$mutant_arg_dir" \
  KIO_TEST_TIME="$fixture/bin/gnu-time" \
  sh "$fixture/ci/all-controlled-time.sh" \
    --impls=kio@js --sample-cases --case-seed=fixed \
    --jobs=1 --compiler-jobs=1 --no-live >"$mutant_log" 2>&1; then
  cat "$mutant_log" >&2
  printf 'ci-all-case-forwarding-selftest: CPU aggregate mutant failed to run\n' >&2
  exit 1
fi
if gnu_cpu_summary_valid "$mutant_log" "$registered_tasks" ||
   ! grep -Eq '^total wall: [0-9]+s   total cpu: 1[.]5s$' "$mutant_log"; then
  cat "$mutant_log" >&2
  printf 'ci-all-case-forwarding-selftest: single-file CPU aggregate mutant did not go red\n' >&2
  exit 1
fi
cp "$cpu_sum_canonical" "$fixture/ci/infra/ci-time-cpu-sum.sh"
if ! cmp -s "$cpu_sum_canonical" "$fixture/ci/infra/ci-time-cpu-sum.sh"; then
  printf 'ci-all-case-forwarding-selftest: CPU aggregate helper was not restored\n' >&2
  exit 1
fi
run_all cpu-aggregate-restored "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js --sample-cases --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live

# The same ci/all.sh probe selects the portable no-CPU summary when GNU time
# formatting is unavailable. Case forwarding remains identical.
run_all non-gnu-time "$fixture/bin/non-gnu-time" "$registered_tasks" \
  --impls=kio@js --sample-cases --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/emissions-tests.args" \
  --impls=kio@js --sample-cases --case-seed=fixed

# A per-corpus numeric override wins over the global all-cases choice.
run_all all-with-emissions-sample "$fixture/bin/gnu-time" "$registered_tasks" \
  --all-impls --all-cases --case-coverage=emissions:1 --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --all-impls --all-cases --case-seed=fixed
assert_args "$LAST_ARG_DIR/emissions-tests.args" \
  --all-impls --case-count=1 --case-seed=fixed

# The inverse override is equally important: emissions remain exhaustive when
# every other corpus is sampled.
run_all sample-with-all-emissions "$fixture/bin/gnu-time" "$registered_tasks" \
  --sample-impls --sample-cases --case-coverage=emissions:all --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --all-impls --sample-impls --sample-cases --case-seed=fixed
assert_args "$LAST_ARG_DIR/emissions-tests.args" \
  --all-impls --sample-impls --all-cases --case-seed=fixed

# Explicit regular implementations remain byte-for-byte the same set for all
# matrix owners when no fixed verifier is requested.
run_all explicit-baseline "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js,kio@rust --sample-cases --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
for owner in golden emissions generative poc castle contrib; do
  case $owner in
    generative)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js,kio@rust ;;
    *)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js,kio@rust --sample-cases --case-seed=fixed ;;
  esac
done

# Preserve caller order as well as membership; a registry union must not sort
# or otherwise rewrite an unrelated explicit implementation list.
run_all explicit-reverse-order "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@rust,kio@js --sample-cases --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
for owner in golden emissions generative poc castle contrib; do
  case $owner in
    generative)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@rust,kio@js ;;
    *)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@rust,kio@js --sample-cases --case-seed=fixed ;;
  esac
done

# Ordinary duplicates are caller-owned bytes, not fixed-verifier duplicates;
# every matrix owner must receive them unchanged.
run_all explicit-duplicate "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js,kio@js,kio@rust --sample-cases --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
for owner in golden emissions generative poc castle contrib; do
  case $owner in
    generative)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js,kio@js,kio@rust ;;
    *)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js,kio@js,kio@rust --sample-cases --case-seed=fixed ;;
  esac
done

# Augmentation preserves the same duplicate regular list while adding one
# owner-private fixed row exactly once.
run_all explicit-duplicate-augment "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js,kio@js,kio@rust --sample-cases \
  --impl-verification=dyn-load-prime --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --impls=kio@js,kio@js,kio@rust,dyn-load-prime@kio-prime \
  --sample-cases --case-seed=fixed
for owner in emissions generative poc castle contrib; do
  case $owner in
    generative)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js,kio@js,kio@rust ;;
    *)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js,kio@js,kio@rust --sample-cases --case-seed=fixed ;;
  esac
done

# A requested fixed verifier augments only its owner, after the unchanged
# regular list. Repeating the same request is an exact no-op.
for augment_label in explicit-augment repeat-augment; do
  case $augment_label in
    explicit-augment) augment_args='--impl-verification=dyn-load-prime' ;;
    repeat-augment)
      augment_args='--impl-verification=dyn-load-prime --impl-verification=dyn-load-prime'
      ;;
  esac
  # shellcheck disable=SC2086 # fixture deliberately expands one or two args.
  run_all "$augment_label" "$fixture/bin/gnu-time" "$registered_tasks" \
    --impls=kio@rust,kio@js --sample-cases $augment_args --case-seed=fixed \
    --jobs=1 --compiler-jobs=1 --no-live
  assert_args "$LAST_ARG_DIR/golden-tests.args" \
    --impls=kio@rust,kio@js,dyn-load-prime@kio-prime --sample-cases \
    --case-seed=fixed
  for owner in emissions generative poc castle contrib; do
    case $owner in
      generative)
        assert_args "$LAST_ARG_DIR/$owner-tests.args" \
          --impls=kio@rust,kio@js ;;
      *)
        assert_args "$LAST_ARG_DIR/$owner-tests.args" \
          --impls=kio@rust,kio@js --sample-cases --case-seed=fixed ;;
    esac
  done
done

# Repeated activation and an already-selected fixed name both deduplicate.
run_all repeat-fixed "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js,dyn-load-prime@kio-prime --sample-cases \
  --impl-verification=dyn-load-prime \
  --impl-verification=dyn-load-prime --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --impls=kio@js,dyn-load-prime@kio-prime --sample-cases \
  --case-seed=fixed
for owner in emissions generative poc castle contrib; do
  case $owner in
    generative)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" --impls=kio@js ;;
    *)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --impls=kio@js --sample-cases --case-seed=fixed ;;
  esac
done

# --sample-impls already retains every fixed verification group; requesting one
# cannot add a second copy or perturb any owner's ordinary sample mode.
run_all sample-dedupe "$fixture/bin/gnu-time" "$registered_tasks" \
  --sample-impls --impl-verification=dyn-load-prime --sample-cases \
  --case-seed=fixed --jobs=1 --compiler-jobs=1 --no-live
for owner in golden emissions generative poc castle contrib; do
  case $owner in
    generative)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" --all-impls --sample-impls ;;
    *)
      assert_args "$LAST_ARG_DIR/$owner-tests.args" \
        --all-impls --sample-impls --sample-cases --case-seed=fixed ;;
  esac
done

# The debug replay seed is validated once by ci/all.sh and reaches only every
run_all public-impl-seed "$fixture/bin/gnu-time" "$registered_tasks" \
  --sample-impls --impl-seed=17 --case-seed=fixed --jobs=1 --compiler-jobs=1 --no-live
grep -Fq 'sample-impl: seed = 17;' "$ra_log" || {
  printf 'ci-all-case-forwarding-selftest: explicit implementation seed was not retained\n' >&2
  exit 1
}
for owner in golden emissions generative poc castle contrib; do
  if [ "$owner" = generative ]; then
    assert_args "$LAST_ARG_DIR/$owner-tests.args" --all-impls --sample-impls
  else
    assert_args "$LAST_ARG_DIR/$owner-tests.args" --all-impls --sample-impls --case-seed=fixed
  fi
done

# --sample-impls corpus task with an exact task scope. Selection-domain behavior
# is covered by run-tests-predispatch-selftest; this fixture proves forwarding.
KIO_TEST_ALL_DEBUG_SAMPLE_IMPL_SEED=4294967295 \
  run_all sample-debug-seed "$fixture/bin/gnu-time" "$registered_tasks" \
    --sample-impls --sample-cases --case-seed=fixed \
    --jobs=1 --compiler-jobs=1 --no-live
unset KIO_TEST_ALL_DEBUG_SAMPLE_IMPL_SEED
for owner in golden emissions generative poc castle contrib; do
  if [ "$(cat "$LAST_ARG_DIR/$owner-tests.impl-seed")" != 4294967295 ] ||
     [ "$(cat "$LAST_ARG_DIR/$owner-tests.impl-scope")" != \
       "checks/orchestrators/$owner-tests" ]; then
    printf 'ci-all-case-forwarding-selftest: debug --sample-impls seed/scope did not reach %s exactly\n' \
      "$owner" >&2
    exit 1
  fi
done
seeded_task_count=$(find "$LAST_ARG_DIR" -name '*.impl-seed' -type f | wc -l | tr -d ' ')
if [ "$seeded_task_count" -ne 6 ]; then
  find "$LAST_ARG_DIR" -name '*.impl-seed' -type f -print >&2
  printf 'ci-all-case-forwarding-selftest: debug --sample-impls seed leaked beyond the six corpus owners\n' >&2
  exit 1
fi

invalid_seed_args=$scratch/args-invalid-debug-seed
invalid_seed_log=$scratch/invalid-debug-seed.log
mkdir "$invalid_seed_args"
set +e
PATH="$fixture/bin:$PATH" \
  TMPDIR="$scratch/tmp" \
  KIO_DEBUG_SAMPLE_IMPL_SEED=01 \
  KIO_TEST_ARG_DIR="$invalid_seed_args" \
  KIO_TEST_SCHEDULER_BIN="$fixture/bin/fake-scheduler" \
  KIO_TEST_SCHEDULE_DIR="$fixture/git-common/kio-ci-schedule" \
  KIO_TEST_TIME="$fixture/bin/gnu-time" \
  sh "$fixture/ci/all-controlled-time.sh" --sample-impls --no-live \
    >"$invalid_seed_log" 2>&1
invalid_seed_status=$?
set -e
if [ "$invalid_seed_status" -ne 2 ] ||
   directory_has_entry "$invalid_seed_args" ||
   ! grep -Fq 'KIO_DEBUG_SAMPLE_IMPL_SEED must be canonical decimal in 0..4294967295' \
     "$invalid_seed_log"; then
  cat "$invalid_seed_log" >&2
  printf 'ci-all-case-forwarding-selftest: invalid debug --sample-impls seed did not fail before task dispatch\n' >&2
  exit 1
fi

wrong_mode_seed_args=$scratch/args-wrong-mode-debug-seed
wrong_mode_seed_log=$scratch/wrong-mode-debug-seed.log
mkdir "$wrong_mode_seed_args"
set +e
PATH="$fixture/bin:$PATH" \
  TMPDIR="$scratch/tmp" \
  KIO_DEBUG_SAMPLE_IMPL_SEED=0 \
  KIO_TEST_ARG_DIR="$wrong_mode_seed_args" \
  KIO_TEST_SCHEDULER_BIN="$fixture/bin/fake-scheduler" \
  KIO_TEST_SCHEDULE_DIR="$fixture/git-common/kio-ci-schedule" \
  KIO_TEST_TIME="$fixture/bin/gnu-time" \
  sh "$fixture/ci/all-controlled-time.sh" --all-impls --no-live \
    >"$wrong_mode_seed_log" 2>&1
wrong_mode_seed_status=$?
set -e
if [ "$wrong_mode_seed_status" -ne 2 ] ||
   directory_has_entry "$wrong_mode_seed_args" ||
   ! grep -Fq 'KIO_DEBUG_SAMPLE_IMPL_SEED requires --sample-impls coverage' \
     "$wrong_mode_seed_log"; then
  cat "$wrong_mode_seed_log" >&2
  printf 'ci-all-case-forwarding-selftest: debug implementation seed without --sample-impls did not fail before task dispatch\n' >&2
  exit 1
fi

# A private fixed implementation routes only to its owner. Other
# implementation-matrix jobs receive an empty set and do not launch; null-root
# checks remain part of the aggregate gate.
run_all fixed-owner-only "$fixture/bin/gnu-time" "$fixed_only_tasks" \
  --impls=dyn-load-prime@kio-prime --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --impls=dyn-load-prime@kio-prime --case-seed=fixed
for owner in emissions generative poc castle contrib; do
  if [ -e "$LAST_ARG_DIR/$owner-tests.args" ]; then
    printf 'ci-all-case-forwarding-selftest: private fixed impl reached %s owner\n' \
      "$owner" >&2
    exit 1
  fi
done

# Root policy maps to the owner's direct spelling; leaf policy stays scoped.
run_all root-sample "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js --all-cases --case-coverage goldens:sample \
  --impl-verification dyn-load-prime \
  --case-coverage=dyn-load-prime:smoke --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --impls=kio@js,dyn-load-prime@kio-prime --sample-cases \
  --case-seed=fixed --case-coverage=dyn-load-prime:smoke

run_all root-numeric "$fixture/bin/gnu-time" "$registered_tasks" \
  --impls=kio@js --sample-cases --case-coverage=goldens:7 --case-seed=fixed \
  --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --impls=kio@js --case-count=7 --case-seed=fixed

run_all local-default "$fixture/bin/gnu-time" "$registered_tasks" \
  --sample-impls --case-seed=fixed --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --all-impls --sample-impls --case-seed=fixed

for full_order in first last; do
  case $full_order in
    first) set -- --case-coverage=dyn-load-prime:all --sample-cases ;;
    last) set -- --sample-cases --case-coverage=dyn-load-prime:all ;;
  esac
  run_all "leaf-full-$full_order" "$fixture/bin/gnu-time" "$registered_tasks" \
    --sample-impls "$@" --case-seed=fixed --jobs=1 --compiler-jobs=1 --no-live
  assert_args "$LAST_ARG_DIR/golden-tests.args" \
    --all-impls --sample-impls --sample-cases --case-seed=fixed \
    --case-coverage=dyn-load-prime:all
done

run_all root-full "$fixture/bin/gnu-time" "$registered_tasks" \
  --sample-impls --sample-cases --case-coverage=goldens:all \
  --case-seed=fixed --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --all-impls --sample-impls --all-cases --case-seed=fixed

run_all full-dedupe "$fixture/bin/gnu-time" "$registered_tasks" \
  --all-impls --impl-verification=dyn-load-prime --all-cases \
  --case-seed=fixed --jobs=1 --compiler-jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" \
  --all-impls --all-cases --case-seed=fixed

run_all_rejected() {
  rar_label=$1
  rar_pattern=$2
  shift 2
  rar_args=$scratch/args-rejected-$rar_label
  rar_log=$scratch/rejected-$rar_label.log
  mkdir "$rar_args"
  set +e
  PATH="$fixture/bin:$PATH" \
    TMPDIR="$scratch/tmp" \
    KIO_TEST_ARG_DIR="$rar_args" \
    KIO_TEST_TIME="$fixture/bin/gnu-time" \
    sh "$fixture/ci/all-controlled-time.sh" "$@" >"$rar_log" 2>&1
  rar_status=$?
  set -e
  if [ "$rar_status" -ne 2 ] || ! grep -Fq -- "$rar_pattern" "$rar_log" ||
     directory_has_entry "$rar_args"; then
    cat "$rar_log" >&2
    printf 'ci-all-case-forwarding-selftest: invalid policy reached task launch: %s\n' \
      "$rar_label" >&2
    exit 1
  fi
}

run_all_rejected wrong-version 'expected --impl-version' --impl-version=other
run_all_rejected repeated-version 'specify --impl-version once' --impl-version=lower --impl-version=upper
run_all_rejected unused-seed 'requires --sample-impls, --impl-version=sample or --impl-version=any' --impl-version=both --impl-seed=4
export KIO_TEST_MISSING=swift/swift6_3
run_all_rejected missing-floor 'required test version unavailable' --impl-version=lower --impls=kio@swift
run_all_rejected missing-both 'required test version unavailable' --impl-version=both --all-impls
complete=$(sed 's/,kio@swift//' "$fixture/ci/hosts")
for version in lower both; do
  run_all "skip-incomplete-$version" "$fixture/bin/gnu-time" "$registered_tasks" --impl-version="$version" --case-seed=fixed --jobs=1 --no-live
  grep -Fxq 'skipping kio@swift (missing swift6_3)' "$ra_log"
  grep -Fxq "host implementations: $complete" "$ra_log"
  assert_args "$LAST_ARG_DIR/generative-tests.args" "--impls=$complete"
done
run_all named-upper "$fixture/bin/gnu-time" "$registered_tasks" --impls=kio@swift --impl-version=upper --case-seed=fixed --jobs=1 --no-live
assert_args "$LAST_ARG_DIR/generative-tests.args" --impls=kio@swift
run_all_rejected missing-full 'required test version unavailable' --all-impls --impl-version=sample
run_all partial-version "$fixture/bin/gnu-time" "$registered_tasks" --impl-version=sample --impl-seed=12 --case-seed=fixed --jobs=1 --no-live
grep -Fq 'unavailable: swift/swift6_3' "$ra_log"
grep -Fq 'sample-impl: seed = 12;' "$ra_log"
assert_args "$LAST_ARG_DIR/golden-tests.args" --all-impls --case-seed=fixed
grep -q 'swift.*swift6_3.*lower.*missing' "$LAST_ARG_DIR/golden-tests.probe"
unset KIO_TEST_MISSING
for version in lower upper both; do
  run_all "version-$version" "$fixture/bin/gnu-time" "$registered_tasks" \
    --impls=kio@ts --impl-version="$version" --case-seed=fixed --jobs=1 --no-live
  assert_args "$LAST_ARG_DIR/golden-tests.args" --impls=kio@ts --case-seed=fixed
  assert_args "$LAST_ARG_DIR/generative-tests.args" --impls=kio@ts
done
run_all_rejected positional 'replace positional selectors' kio@js
run_all_rejected conflicting-pools 'choose --all-impls' --all-impls --impls=kio@js
run_all_rejected empty-pool 'expected --impls' --impls=
run_all_rejected unknown-host 'unknown implementation' --impls=kio@bogus
export KIO_TEST_MISSING=all
run_all_rejected unavailable 'no available host implementations' --sample-impls
export KIO_TEST_MISSING=haskell/development
run_all_rejected incomplete 'required implementation unavailable: kio@haskell' --all-impls
run_all_rejected sampled-missing 'required implementation unavailable: kio@haskell' --sample-impls --impls=kio@js,kio@haskell
run_all automatic "$fixture/bin/gnu-time" "$registered_tasks" --case-seed=fixed --jobs=1 --no-live
available=$(sed 's/,kio@haskell//' "$fixture/ci/hosts")
grep -Fxq "host implementations: $available" "$ra_log"
assert_args "$LAST_ARG_DIR/generative-tests.args" "--impls=$available"
assert_args "$LAST_ARG_DIR/golden-tests.args" "--impls=$available,kio-prime@js,dyn-load-prime@kio-prime" --case-seed=fixed
unset KIO_TEST_MISSING
run_all named-sample "$fixture/bin/gnu-time" "$registered_tasks" --sample-impls --impls=kio@js,kio@rust --impl-seed=17 --case-seed=fixed --jobs=1 --no-live
assert_args "$LAST_ARG_DIR/golden-tests.args" --impls=kio@js,kio@rust --sample-impls --case-seed=fixed

run_all_rejected unknown-verification 'unknown implementation-verification scope' \
  --impls=kio@js --impl-verification=does-not-exist
run_all_rejected root-as-verification 'requires a fixed-verification scope' \
  --impls=kio@js --impl-verification=goldens
run_all_rejected inactive-leaf 'targets inactive verification scope dyn-load-prime' \
  --impls=kio@js --case-coverage=dyn-load-prime:smoke
run_all_rejected unknown-named 'unknown named case policy no-such-set' \
  --impls=kio@js --impl-verification=dyn-load-prime \
  --case-coverage=dyn-load-prime:no-such-set
run_all_rejected zero-policy 'invalid case-coverage policy: 0' \
  --impls=kio@js --case-coverage=goldens:0
run_all_rejected padded-zero-policy 'invalid case-coverage policy: 00' \
  --impls=kio@js --case-coverage=goldens:00
run_all_rejected empty-verification '--impl-verification requires a value' \
  --impls=kio@js --impl-verification=
run_all_rejected empty-coverage '--case-coverage requires a value' \
  --impls=kio@js --case-coverage=
run_all_rejected old-migration \
  'use --case-coverage=emissions:1' --impls=kio@js --emissions=1

printf 'ci-all-case-forwarding-selftest: ok (registry routing; exact CPU sum for %s jobs; single-file 1.5s mutant rejected and restored)\n' \
  "$registered_tasks"
