#!/bin/sh
# Exercise coverage isolation and evidence rejection without compiling.
set -eu
SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
scratch_parent=${TMPDIR:-"$REPO_ROOT/target"}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "$scratch_parent/coverage-isolation.XXXXXX")
trap 'rm -rf "$scratch"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
fake=$scratch/repo
mkdir -p "$fake/reports" "$fake/ci/checks/orchestrators/lib" "$fake/kio-rs" \
  "$fake/ci/infra/kio-gen-rs" "$fake/ci/infra/kio-prime-check-rs" "$fake/ci/infra/kio-test-runner-rs"
cp "$REPO_ROOT/reports/kio-gen-coverage-delta.sh" "$fake/reports/"
cp "$REPO_ROOT/ci/checks/orchestrators/lib/common.sh" "$fake/ci/checks/orchestrators/lib/"
mkdir "$scratch/ordinary-target"
printf 'ordinary target sentinel\n' >"$scratch/sentinel"
cp "$scratch/sentinel" "$scratch/ordinary-target/sentinel"
ln -s "$scratch/ordinary-target" "$fake/kio-rs/target"
STUB_LOG=$scratch/cargo.log
SELECTION_LOG=$scratch/selection.log
export STUB_LOG SELECTION_LOG
cat >"$fake/ci/schedule.sh" <<'EOF'
#!/bin/sh
set -eu
[ "$1" = --prepare ]
[ -z "${LLVM_PROFILE_FILE:-}${CARGO_LLVM_COV:-}" ]
printf '%s\n' "$0"
EOF
cat >"$fake/ci/cargo.sh" <<'EOF'
#!/bin/sh
set -eu
case "$*" in
  'llvm-cov --version') exit 0 ;;
  *clean*) printf 'shared clean attempted\n' >>"$STUB_LOG"; exit 90 ;;
  'llvm-cov --release show-env --export-prefix'|'llvm-cov show-env --export-prefix')
    [ -n "${CARGO_TARGET_DIR:-}" ] || { printf 'show-env used ordinary target\n' >&2; exit 91; }
    target=$CARGO_TARGET_DIR
    [ "${SCENARIO:-}" != wrong-target ] || target=$PWD/target
    printf "export RUSTFLAGS='-C instrument-coverage'\nexport LLVM_PROFILE_FILE='%s/build.profraw'\nexport CARGO_LLVM_COV=1\nexport CARGO_LLVM_COV_TARGET_DIR='%s'\n" "$target" "$target"
    ;;
  'llvm-cov --release report --lcov --failure-mode=any')
    total=10
    hit=0
    for raw in "$CARGO_TARGET_DIR/"*.profraw; do
      [ -e "$raw" ] || continue
      case "$(cat "$raw")" in
        golden) hit=$((hit + 5)) ;;
        repeated-golden) hit=$((hit + 6)) ;;
        generated)
          hit=$((hit + 1))
          [ "${SCENARIO:-}" != denominator ] || total=11
          ;;
        *) exit 89 ;;
      esac
    done
    printf 'SF:src/normalization.rs\nDA:1,%s\nLF:%s\nLH:%s\nend_of_record\n' "$hit" "$total" "$hit"
    ;;
  build*)
    target=${CARGO_TARGET_DIR:-$PWD/target}
    case "$PWD:$*" in
      */kio-rs:'build --release --bin kio')
        [ "${RUSTFLAGS:-}" = '-C instrument-coverage' ] || exit 92
        case "$target" in */coverage) ;; *) exit 93 ;; esac
        mkdir -p "$target/release"
        printf '#!/bin/sh\n[ "${SCENARIO:-}" != no-profiles ] || exit 0\ncase "${SCENARIO:-}:$LLVM_PROFILE_FILE" in no-gen-profiles:*with-kio-gen-gen*) exit 0 ;; esac\nprintf profile >"$LLVM_PROFILE_FILE"\n' >"$target/release/kio"
        chmod +x "$target/release/kio"
        ;;
      *)
        [ -z "${LLVM_PROFILE_FILE:-}${CARGO_LLVM_COV:-}${RUSTFLAGS:-}" ] || exit 94
        for arg in "$@"; do
          if [ "${next:-}" = 1 ]; then target=$arg; next=0; fi
          [ "$arg" != --target-dir ] || next=1
        done
        mkdir -p "$target/release"
        case "$PWD" in
          */kio-gen-rs)
            printf '#!/bin/sh\nmkdir -p "$2"\n' >"$target/release/kio-gen"
            chmod +x "$target/release/kio-gen"
            ;;
          */kio-rs) printf '#!/bin/sh\nexit 0\n' >"$target/release/kio-prime" ;;
          */kio-prime-check-rs) printf '#!/bin/sh\nexit 0\n' >"$target/release/kio-prime-check" ;;
          */kio-test-runner-rs)
            printf '#!/bin/sh\nexit 0\n' >"$target/release/kio-test-runner-js"
            printf '#!/bin/sh\nexit 0\n' >"$target/release/kio-test-runner-rust"
            ;;
          *) : ;;
        esac
        ;;
    esac
    ;;
  *) printf 'unexpected stub cargo: %s\n' "$*" >&2; exit 95 ;;
esac
EOF
cat >"$fake/ci/run-tests.sh" <<'EOF'
#!/bin/sh
set -eu
[ -z "${LLVM_PROFILE_FILE:-}${CARGO_LLVM_COV:-}${RUSTFLAGS:-}" ] || exit 98
for arg in "$@"; do
  case "$arg" in
    --cases-dir=*) cases=${arg#*=} ;;
    --impl-def=*) compiler=${arg#*,kio=}; compiler=${compiler%%,*} ;;
  esac
done
case "$compiler" in */run-*/bin/*/kio) ;; *) printf 'ordinary compiler executed\n' >&2; exit 96 ;; esac
case "$(sed -n '$p' "$compiler")" in "exec '"*"/run-"*"/bin/kio' "*) ;; *) exit 97 ;; esac
cohort=$(basename "$(dirname "$compiler")")
profile=$(sed -n "s/^LLVM_PROFILE_FILE='\(.*\)'$/\1/p" "$compiler")
[ "${profile##*/}" = "$cohort-%m.profraw" ] || { printf 'unbounded or foreign cohort profile pattern\n' >&2; exit 99; }
name=golden
case "$cases" in */kio-gen-batch) name=generated ;; esac
printf '%s\n' "$name" >>"$SELECTION_LOG"
sh "$compiler"
profile_kind=$name
# Identical implementation/case rows can reach different lines on repeated
# executions, for example in cache hit/miss code.
case "$name:$cohort" in
  golden:with-kio-gen-*) profile_kind=repeated-golden ;;
esac
if [ -f "$profile" ]; then
  printf '%s\n' "$profile_kind" >"$profile"
fi
case "${SCENARIO:-}:$name" in
  no-golden-rows:golden|no-gen-rows:generated) ;;
  *) printf 'pass [kio@js] %s\n  kio@js: 1 passed, 0 failed\n' "$name" ;;
esac
if [ "$name" = golden ]; then printf 'pass [check@kio] rejection\n'; fi
printf 'pass [invariants@%s] %s\n' "$(basename "$compiler")" "$name"
EOF

for SCENARIO in good zero-count wrong-target no-profiles no-gen-profiles no-golden-rows no-gen-rows denominator; do
  export SCENARIO
  : >"$SELECTION_LOG"
  count=1
  [ "$SCENARIO" != zero-count ] || count=0
  status=0
  sh "$fake/reports/kio-gen-coverage-delta.sh" --impls=kio@js "--count=$count" --seed=42 --keep-work \
    >"$scratch/$SCENARIO.log" 2>&1 || status=$?
  if [ "$SCENARIO" = good ] || [ "$SCENARIO" = zero-count ]; then
    [ "$status" = 0 ] || { cat "$scratch/$SCENARIO.log" >&2; exit 1; }
    delta=10.00
    [ "$SCENARIO" != zero-count ] || delta=0.00
    if ! grep -Fxq "  kio-gen delta: +$delta%" "$scratch/$SCENARIO.log"; then
      cat "$scratch/$SCENARIO.log" >&2
      printf 'incorrect same-cohort delta in %s\n' "$SCENARIO" >&2
      exit 1
    fi
    printf 'golden\n' >"$scratch/expected-selection"
    run_dir=$(sed -n 's/^  logs: //p' "$scratch/$SCENARIO.log")
    grep -Fxq 'pass [kio@js] golden' "$run_dir/baseline-goldens-selected.txt"
    grep -Fxq 'pass [check@kio] rejection' "$run_dir/baseline-goldens-selected.txt"
    [ "$(wc -l <"$run_dir/baseline-goldens-selected.txt")" -eq 2 ]
    grep -Fxq 'golden' "$run_dir/baseline-profiles/"*.profraw
    if [ "$SCENARIO" = good ]; then
      printf 'generated\n' >>"$scratch/expected-selection"
      grep -Fxq 'pass [kio@js] generated' "$run_dir/with-kio-gen-kio-gen-selected.txt"
      grep -Fxq 'generated' "$run_dir/with-kio-gen-profiles/"*.profraw
    else
      [ ! -e "$run_dir/with-kio-gen-profiles" ]
      cmp "$run_dir/baseline.lcov" "$run_dir/with-kio-gen.lcov"
    fi
    cmp "$scratch/expected-selection" "$SELECTION_LOG"
    [ ! -e "$STUB_LOG" ]
    cmp "$scratch/sentinel" "$scratch/ordinary-target/sentinel"
  else
    [ "$status" -ne 0 ] || { printf 'accepted invalid %s evidence\n' "$SCENARIO" >&2; exit 1; }
    case "$SCENARIO" in
      wrong-target) message='coverage target differs from isolated target' ;;
      no-profiles) message='missing baseline-golden profiles' ;;
      no-gen-profiles) message='missing with-kio-gen-gen profiles' ;;
      no-golden-rows) message='no successful golden rows' ;;
      no-gen-rows) message='no successful generated rows' ;;
      denominator) message='coverage denominators differ between passes' ;;
    esac
    grep -q "$message" "$scratch/$SCENARIO.log" || { cat "$scratch/$SCENARIO.log" >&2; exit 1; }
  fi
done
if grep -q '%p' "$REPO_ROOT/reports/equiv-eval-reachability.sh" \
  || ! grep -Fq 'unit-%m.profraw' "$REPO_ROOT/reports/equiv-eval-reachability.sh" \
  || [ "$(grep -Fc "\$prefix-%m.profraw" "$REPO_ROOT/reports/equiv-eval-reachability.sh")" -ne 2 ]; then
  printf 'normalizer cohort profiles require bounded merge pools\n' >&2; exit 1
fi
printf 'kio-gen-coverage-isolation-selftest: isolated execution and evidence rejection pass\n'
