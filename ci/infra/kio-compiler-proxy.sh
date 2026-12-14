#!/bin/sh
#
# Admit semantic Kio compiler commands launched by the corpus harness.
#
# POSIX sh only.

set -eu

# Harness launchers live in bin/ beside the per-case metadata. Preserve
# shell directory resolution for other invocation paths.
bin_dir=${0%/*}
case "$bin_dir" in
  */../*|*\\*) proxy_dir= ;;
  */bin) proxy_dir=${bin_dir%bin} ;;
  *) proxy_dir= ;;
esac
if [ -z "$proxy_dir" ]; then
  proxy_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd) || exit 2
fi
tool=${0##*/}
real_tool=
if [ -f "$proxy_dir/real/$tool.path" ]; then
  IFS= read -r real_tool <"$proxy_dir/real/$tool.path" || real_tool=
fi

if [ -z "$real_tool" ] || [ ! -x "$real_tool" ]; then
  printf 'error: Kio compiler proxy has no resolved %s command\n' "$tool" >&2
  exit 2
fi

# Kio's global --no-cache flag is accepted anywhere. Classify the first two
# remaining words conservatively: semantic and unknown commands take a permit;
# cheap formatting, repository-management, and CLI-information commands do
# not retain one for their whole process. The exact package-roundtrip helper
# only parses and renders a copied manifest. The output-plan helper reads
# manifests and checks paths before the typed artifact checks build. The actual
# build takes its own permit. Other debug commands remain admitted.
subcommand=
debug_subcommand=
for arg in "$@"; do
  [ "$arg" = --no-cache ] && continue
  if [ -z "$subcommand" ]; then
    subcommand=$arg
  else
    debug_subcommand=$arg
    break
  fi
done

admit=1
case "$subcommand" in
  ''|-h|--help|-V|--version|fmt|cache|dep|init|completions)
    admit=0
    ;;
  debug)
    case "$debug_subcommand" in
      kio-prime-roundtrip-package|build-output-plan) admit=0 ;;
    esac
    ;;
esac

if [ "$admit" = 0 ]; then
  exec "$real_tool" "$@"
fi

IFS= read -r admission <"$proxy_dir/admission-path" || {
  printf 'error: Kio compiler proxy has no admission command\n' >&2
  exit 2
}
[ -n "$admission" ] || {
  printf 'error: Kio compiler proxy has an empty admission command\n' >&2
  exit 2
}
# The semantic Kio compiler typechecks and emits host source; it does not invoke
# the test runner's configured native-compiler wrapper. Tell the generic facade
# that this current command cannot start that daemon. schedule.sh consumes the
# marker before launching the compiler, so a nested command must classify
# itself independently.
KIO_CI_SCHEDULE_READINESS=SKIP
export KIO_CI_SCHEDULE_READINESS
record_equiv_test() {
  [ "$subcommand" = test ] && [ -n "${KIO_TEST_EQUIV_SCOPE:-}" ] || return 0
  for arg do
    case "$arg" in --help|-h) return 0 ;; esac
  done
  {
    IFS= read -r equiv_workdir
    IFS= read -r equiv_sources
    IFS= read -r equiv_status
  } <"$KIO_TEST_EQUIV_SCOPE/inputs"
  [ "$status" = "$equiv_status" ] || return 0
  equiv_cwd=$(pwd -P) || return 1
  if [ "$equiv_cwd" = "$equiv_workdir" ]; then
    : >"$KIO_TEST_EQUIV_SCOPE/discharged"
    return
  fi
  # Scratch packages may stage authored sources in a new root. Require a
  # matching case-owned law at that root rather than accepting an unrelated
  # successful test. Audits still check which laws a selector reaches.
  while IFS= read -r equiv_source; do
    equiv_copy="$equiv_cwd/${equiv_source##*/}"
    if [ -f "$equiv_copy" ] && cmp -s "$equiv_source" "$equiv_copy"; then
      : >"$KIO_TEST_EQUIV_SCOPE/discharged"
      return
    fi
  done <"$equiv_sources"
}

# Only package compilations launched through a corpus proxy participate. The
# runner and host program retain their ordinary environment and exit status.
case "$subcommand" in
  check|build|test)
    if [ -n "${KIO_TEST_WARNING_DIR:-}" ]; then
      check_raw=0
      deny_warnings=0
      value=0
      for arg do
        if [ "$value" = warning ]; then
          case "${KIO_TEST_WARNING_INPUT:-}:$arg" in
            emitted-prime:unused-binding|emitted-prime:unused-import|emitted-prime:unused-private-declaration|emitted-prime:unused-scoped-declaration) ;;
            *) check_raw=1 ;;
          esac
          value=0
          continue
        fi
        if [ "$value" = 1 ]; then value=0; continue; fi
        case "$subcommand:$arg" in
          build:--) break ;;
          build:--package|build:--pkg) value=1 ;;
          *:--ignore-warning) value=warning ;;
          check:--deny-warnings) deny_warnings=1 ;;
          *:--help|*:-h) exec sh "$admission" --resource compiler -- "$real_tool" "$@" ;;
        esac
      done
      report_kind=report
      source_inventory=full
      if [ "${KIO_TEST_WARNING_INPUT:-}" = emitted-prime ]; then
        report_kind=emitted
        source_inventory=operational-only
        unset KIO_TEST_WARNING_INPUT
      fi
      report=$(mktemp "$KIO_TEST_WARNING_DIR/$report_kind.$subcommand.XXXXXXXX") || exit 2
      status=0
      KIO_DEBUG_CORPUS_WARNING_SCOPE="$source_inventory" KIO_DEBUG_CORPUS_WARNING_REPORT="$report" \
        sh "$admission" --resource compiler -- "$real_tool" "$@" || status=$?
      if [ -s "$report" ]; then
        if [ "$status" -ne 0 ] || [ "$check_raw" -eq 1 ] || [ -f "$KIO_TEST_WARNING_CASE/expected.warnings.json" ]; then
          checker=${admission%/*}/infra/corpus-warnings.py
          if ! details=$("$KIO_TEST_WARNING_PYTHON" "$checker" "$subcommand" "$KIO_TEST_WARNING_CASE" "$report" 2>&1); then
            failure="$KIO_TEST_WARNING_DIR/failed.${report##*.}"
            printf '%s\n' "$details" >"$failure"
            cat "$failure" >&2
            exit 1
          fi
          if [ "$status" -eq 90 ]; then
            [ "$deny_warnings" -eq 0 ] || exit 90
            status=0
          fi
        fi
      elif [ "$status" -eq 90 ] || { [ "$status" -eq 0 ] && [ "$report_kind" = emitted ]; }; then
        failure="$KIO_TEST_WARNING_DIR/failed.${report##*.}"
        printf 'corpus warnings: compiler returned status %s without a diagnostic report\n' "$status" >"$failure"
        cat "$failure" >&2
        exit 1
      fi
      if [ ! -s "$report" ]; then
        case "$subcommand:$status" in
          check:1[0-6]|test:1[0-6]|check:20|test:20)
            invalid=$(mktemp "$KIO_TEST_WARNING_DIR/invalid.XXXXXXXX") || exit 2
            pwd -P >"$invalid"
            ;;
        esac
      fi
      record_equiv_test "$@"
      exit "$status"
    fi
    ;;
esac
exec sh "$admission" --resource compiler -- "$real_tool" "$@"
