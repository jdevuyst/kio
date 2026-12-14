#!/bin/sh

# Pin the regular-target + Kio' batching path and its fail-closed legacy
# fallback without invoking Kio or a host compiler.

set -eu

TAB=$(printf '\t')
SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
ROUNDTRIP=${ROUNDTRIP:-"$REPO_ROOT/ci/checks/per-case/kio-prime-roundtrip.sh"}

scratch_parent=${TMPDIR:-"$REPO_ROOT/target"}
mkdir -p "$scratch_parent"
scratch=$(mktemp -d "$scratch_parent/kio-prime-roundtrip-batching.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
mkdir -p "$scratch/bin" "$scratch/cases" "$scratch/tmp"
command_log=$scratch/commands.log
: >"$command_log"

cat >"$scratch/bin/kio-full" <<'EOF'
#!/bin/sh
set -eu

[ -z "${KIO_TEST_WARNING_INPUT:-}" ] || exit 77
mode=ok
[ ! -f FIXTURE_MODE ] || IFS= read -r mode <FIXTURE_MODE
log_command() {
  printf '%s\t%s\t%s\t%s\t%s\n' "$KIO_TEST_RUN_LABEL" "$1" "$mode" \
    "${2:--}" "$PWD" >>"$KIO_TEST_COMMAND_LOG"
}
write_artifact() {
  out=$1 payload=$2
  mkdir -p "$out/nested"
  printf '%s\n' "$payload" >"$out/artifact.txt"
  printf 'nested\000bytes\n' >"$out/nested/bytes.bin"
}
write_prime() {
  mkdir -p __kio_roundtrip_prime
  cp ./*.pkg.kio FIXTURE_MODE __kio_roundtrip_prime/
  printf 'mod main;\n' >__kio_roundtrip_prime/main.kio
  printf 'mod second;\n' >__kio_roundtrip_prime/second.kio
  mkdir -p __kio_roundtrip_prime/out
  printf 'excluded\n' >__kio_roundtrip_prime/out/generated.kio
}

if [ "${1:-}" = debug ] &&
   [ "${2:-}" = kio-prime-roundtrip-package ]; then
  [ "$#" -eq 4 ] || exit 77
  pkg_path=$3
  selected_target=$4
  [ ! -f "${pkg_path%/*}/FIXTURE_MODE" ] ||
    IFS= read -r mode <"${pkg_path%/*}/FIXTURE_MODE"
  log_command augment "$selected_target"
  case "$mode" in
    package-internal-match)
      printf 'synthetic package read error\n' >&2
      exit 1
      ;;
    package-parse-*)
      printf 'synthetic package parse error\n' >&2
      exit 11
      ;;
  esac
  [ "$mode" != inapplicable ] || exit 0
  package_name=$(sed -n 's/^pkg \([^;]*\);$/\1/p' "$pkg_path")
  [ -n "$package_name" ] || exit 78
  printf 'pkg %s;\n\nbuild {\n  cache ();\n\n  target (%s, "__kio_roundtrip_target") {\n' \
    "$package_name" "$selected_target"
  if grep -Fq '// }' "$pkg_path"; then
    printf '    // }\n'
  fi
  printf '    out "__kio_roundtrip_target/";\n  };\n\n'
  printf '  target (kio-prime, "__kio_roundtrip_prime") {\n    out "__kio_roundtrip_prime/";\n  }\n}\n'
  exit 0
fi

no_cache=0
if [ "${1:-}" = --no-cache ]; then no_cache=1; shift; fi
[ "${1:-}" = build ] || exit 75
shift
target=${1:-}
log_command build-attempt "$target"
shift || :
set -- ./*.pkg.kio "$@"
pkg_path=$1
shift
pkg_selector=$(basename "$pkg_path" .pkg.kio)
if ! grep -Fq 'target (ts, "__kio_roundtrip_target") {' "$pkg_path" ||
   ! grep -Fq 'out "__kio_roundtrip_target/";' "$pkg_path" ||
   ! grep -Fq 'target (kio-prime, "__kio_roundtrip_prime") {' "$pkg_path" ||
   ! grep -Fq 'out "__kio_roundtrip_prime/";' "$pkg_path"; then
  printf 'roundtrip rewrote the wrong target output\n' >&2
  exit 70
fi
if ! awk '
  $1 == "target" && $2 == "(ts," && $4 == "{" { in_selected = 1; next }
  in_selected && $1 == "};" { in_selected = 0; selected_closed = 1; next }
  $1 == "target" && $2 == "(kio-prime," && $4 == "{" {
    prime_found = 1
    if (!selected_closed) invalid = 1
  }
  END { exit(prime_found && selected_closed && !invalid ? 0 : 1) }
' "$pkg_path"; then
  printf 'roundtrip produced a nested or missing kio-prime target\n' >&2
  exit 70
fi
if [ "$no_cache" = 1 ] && [ "${1:-}" = __kio_roundtrip_prime ]; then
  [ "$#" -eq 3 ] && [ "$2" = --package ] && [ "$3" = "$pkg_selector" ] || exit 69
  log_command combined "$target"
  case "$mode" in
    ok|mismatch|line-endings|extra-dir|artifact-link|verifier-fail|combined-missing-direct|combined-missing-prime)
      [ "$mode" = combined-missing-direct ] || \
        write_artifact __kio_roundtrip_target verified
      [ "$mode" = combined-missing-prime ] || write_prime
      exit 0
      ;;
    *)
      mkdir -p __kio_roundtrip_target __kio_roundtrip_prime
      printf 'partial\n' >__kio_roundtrip_target/partial
      printf 'partial\n' >__kio_roundtrip_prime/partial
      printf 'combined sentinel\n' >&2
      exit 71
      ;;
  esac
fi
if [ "$no_cache" = 1 ] && [ "$target" = __kio_roundtrip_target ]; then
  [ "$#" -eq 2 ] && [ "$1" = --package ] && [ "$2" = "$pkg_selector" ] || exit 68
  log_command direct "$target"
  if [ -e __kio_roundtrip_target ] || [ -e __kio_roundtrip_prime ]; then
    printf 'partial combined output survived fallback cleanup\n' >&2
    exit 72
  fi
  [ "$mode" != direct-fail ] || exit 73
  write_artifact __kio_roundtrip_target verified
  exit 0
fi
if [ "$no_cache" = 1 ] && [ "$target" = __kio_roundtrip_prime ]; then
  [ "$#" -eq 2 ] && [ "$1" = --package ] && [ "$2" = "$pkg_selector" ] || exit 67
  log_command prime "$target"
  [ "$mode" != prime-fail ] || exit 74
  [ "$mode" = missing-prime-output ] || write_prime
  exit 0
fi
exit 76
EOF

cat >"$scratch/bin/kio-prime" <<'EOF'
#!/bin/sh
set -eu
[ "${KIO_TEST_WARNING_INPUT:-}" = emitted-prime ] || exit 81
[ "${1:-}" = --no-cache ] && shift
[ "${1:-}" = build ] || exit 81
shift
for kind in unused-binding unused-import unused-private-declaration unused-scoped-declaration; do
  [ "${1:-}" = --ignore-warning ] && [ "${2:-}" = "$kind" ] || exit 81
  shift 2
done
target=$1
[ "$#" -eq 3 ] && [ "$2" = --package ] || exit 81
mode=ok
[ ! -f FIXTURE_MODE ] || IFS= read -r mode <FIXTURE_MODE
printf '%s\treduced\t%s\t%s\t%s\n' "$KIO_TEST_RUN_LABEL" "$mode" "$target" \
  "$PWD" >>"$KIO_TEST_COMMAND_LOG"
mkdir -p __kio_roundtrip_target/nested
printf 'verified\n' >__kio_roundtrip_target/artifact.txt
printf 'nested\000bytes\n' >__kio_roundtrip_target/nested/bytes.bin
case "$mode" in
  mismatch) printf 'nested\000Bytes\n' >__kio_roundtrip_target/nested/bytes.bin ;;
  line-endings) printf 'verified\r\n' >__kio_roundtrip_target/artifact.txt ;;
  extra-dir) mkdir __kio_roundtrip_target/empty ;;
  artifact-link) ln -s missing __kio_roundtrip_target/broken ;;
esac
EOF

cat >"$scratch/bin/prime-check" <<'EOF'
#!/bin/sh
set -eu
printf '%s\tverifier\t%s\t-\t%s\n' "$KIO_TEST_RUN_LABEL" "$KIO_TEST_MODE" \
  "$1" >>"$KIO_TEST_COMMAND_LOG"
[ "$#" -eq 2 ] || exit 1
for file do
  case "$file" in
    */main.kio) grep -qx 'mod main;' "$file" || exit 1 ;;
    */second.kio) grep -qx 'mod second;' "$file" && [ "$KIO_TEST_MODE" != verifier-fail ] || exit 1 ;;
    *) exit 1 ;;
  esac
done
EOF

chmod +x "$scratch/bin/kio-full" "$scratch/bin/kio-prime" \
  "$scratch/bin/prime-check"

make_case() {
  name=$1 mode=$2 expected_exit=$3 hazard=${4:-}
  manifest_target=ts
  [ "$hazard" != missing-target ] || manifest_target=js
  case_dir=$scratch/cases/$name
  mkdir -p "$case_dir/workdir"
  printf '%s\n' "$mode" >"$case_dir/workdir/FIXTURE_MODE"
  cat >"$case_dir/workdir/$name.pkg.kio" <<EOF
pkg $name;

build {
  target $manifest_target {
EOF
  if [ "$hazard" = brace-comment ]; then
    printf '    // }\n' >>"$case_dir/workdir/$name.pkg.kio"
  fi
  cat >>"$case_dir/workdir/$name.pkg.kio" <<EOF
    out "out/ts/";
  };
  target python {
    out "original/python/";
  }
}
EOF
  printf '%s\n' "$expected_exit" >"$case_dir/expected.exit"
}

make_case ok ok 0
make_case combined-regression combined-regression 0
make_case direct-fail direct-fail 0
make_case prime-fail prime-fail 0
make_case mismatch mismatch 0
make_case verifier-fail verifier-fail 0
make_case line-endings line-endings 0
make_case extra-dir extra-dir 0
make_case artifact-link artifact-link 0
make_case missing-prime-output missing-prime-output 0
make_case combined-missing-direct combined-missing-direct 0
make_case combined-missing-prime combined-missing-prime 0
make_case nonzero nonzero 14
make_case brace-comment ok 0 brace-comment
make_case inapplicable inapplicable 0 missing-target
make_case package-parse-match package-parse-match 11
make_case package-parse-expected-success package-parse-expected-success 0
make_case package-parse-mismatch package-parse-mismatch 12
make_case package-internal-match package-internal-match 1

run_case() {
  label=$1 expected_status=$2
  log=$scratch/$label.log
  status=0
  (
    cd "$scratch/cases/$label"
    TMPDIR="$scratch/tmp" KIO_BIN="$scratch/bin/kio-full" \
      KIO_PRIME_BIN="$scratch/bin/kio-prime" \
      KIO_PRIME_CHECK_BIN="${3:-$scratch/bin/prime-check}" KIO_TARGET=ts \
      KIO_TEST_COMMAND_LOG="$command_log" KIO_TEST_RUN_LABEL="$label" \
      KIO_TEST_MODE=$(cat workdir/FIXTURE_MODE) sh "$ROUNDTRIP"
  ) >"$log" 2>&1 || status=$?
  if [ "$status" -ne "$expected_status" ]; then
    cat "$log" >&2
    printf 'kio-prime-roundtrip-batching-selftest: %s exited %s, expected %s\n' \
      "$label" "$status" "$expected_status" >&2
    exit 1
  fi
}

event_count() {
  awk -F "$TAB" -v label="$1" -v event="$2" \
    '$1 == label && $2 == event { count++ } END { print count + 0 }' \
    "$command_log"
}
assert_count() {
  actual=$(event_count "$1" "$2")
  if [ "$actual" -ne "$3" ]; then
    printf 'kio-prime-roundtrip-batching-selftest: %s expected %s %s events, got %s\n' \
      "$1" "$3" "$2" "$actual" >&2
    exit 1
  fi
}
assert_failure() {
  if ! grep -Eq "$2" "$scratch/$1.log"; then
    cat "$scratch/$1.log" >&2
    printf 'kio-prime-roundtrip-batching-selftest: %s lost failure attribution\n' \
      "$1" >&2
    exit 1
  fi
}

verifier=$scratch/bin/prime-check
case "${OS:-}:${MSYSTEM:-}" in
  Windows_NT:*|*:MINGW*|*:MSYS*|*:CYGWIN*) verifier=$(cygpath -m "$verifier") ;;
esac
run_case ok 0 "$verifier"
assert_count ok build-attempt 1
assert_count ok combined 1
assert_count ok direct 0
assert_count ok prime 0
assert_count ok verifier 1
assert_count ok reduced 1

run_case combined-regression 1
assert_count combined-regression combined 1
assert_count combined-regression direct 1
assert_count combined-regression prime 1
assert_count combined-regression verifier 0
assert_count combined-regression reduced 0
assert_failure combined-regression 'multi-target.*regression'

run_case direct-fail 0
assert_count direct-fail combined 1
assert_count direct-fail direct 1
assert_count direct-fail prime 0
assert_count direct-fail reduced 0

run_case prime-fail 1
assert_count prime-fail combined 1
assert_count prime-fail direct 1
assert_count prime-fail prime 1
assert_count prime-fail reduced 0
assert_failure prime-fail 'full compiler failed to emit Kio'

run_case mismatch 1
assert_count mismatch combined 1
assert_count mismatch direct 0
assert_count mismatch prime 0
assert_count mismatch reduced 1
assert_failure mismatch 'bytes.bin'
run_case line-endings 1
assert_failure line-endings 'artifact.txt'
run_case extra-dir 1
assert_failure extra-dir 'empty'
run_case artifact-link 1
assert_failure artifact-link 'symbolic link'

run_case verifier-fail 1
assert_count verifier-fail combined 1
assert_count verifier-fail verifier 1
assert_count verifier-fail reduced 0
assert_failure verifier-fail 'emitted module verification failed'

run_case missing-prime-output 1
assert_count missing-prime-output combined 1
assert_count missing-prime-output direct 1
assert_count missing-prime-output prime 1
assert_count missing-prime-output verifier 0
assert_count missing-prime-output reduced 0
assert_failure missing-prime-output 'Kio build succeeded but .*__kio_roundtrip_prime was not created'

run_case combined-missing-direct 1
assert_count combined-missing-direct combined 1
assert_count combined-missing-direct direct 0
assert_count combined-missing-direct prime 0
assert_count combined-missing-direct verifier 0
assert_count combined-missing-direct reduced 0
assert_failure combined-missing-direct 'direct build succeeded but .*__kio_roundtrip_target was not created'

run_case combined-missing-prime 1
assert_count combined-missing-prime combined 1
assert_count combined-missing-prime direct 0
assert_count combined-missing-prime prime 0
assert_count combined-missing-prime verifier 0
assert_count combined-missing-prime reduced 0
assert_failure combined-missing-prime 'Kio build succeeded but .*__kio_roundtrip_prime was not created'

run_case nonzero 0
assert_count nonzero combined 0
assert_count nonzero direct 1
assert_count nonzero prime 1
assert_count nonzero verifier 1
assert_count nonzero reduced 1

run_case brace-comment 0 ../../bin/prime-check
assert_count brace-comment build-attempt 1
assert_count brace-comment combined 1
assert_count brace-comment direct 0
assert_count brace-comment prime 0
assert_count brace-comment augment 1
assert_count brace-comment verifier 1
assert_count brace-comment reduced 1

run_case inapplicable 0
assert_count inapplicable augment 1
assert_count inapplicable build-attempt 0
assert_count inapplicable combined 0
assert_count inapplicable direct 0
assert_count inapplicable prime 0
assert_count inapplicable verifier 0
assert_count inapplicable reduced 0

run_case package-parse-match 0
assert_count package-parse-match augment 1
assert_count package-parse-match build-attempt 0
assert_failure package-parse-match 'synthetic package parse error'

run_case package-parse-expected-success 1
assert_count package-parse-expected-success augment 1
assert_count package-parse-expected-success build-attempt 0
assert_failure package-parse-expected-success 'cannot prepare package manifest'

run_case package-parse-mismatch 1
assert_count package-parse-mismatch augment 1
assert_count package-parse-mismatch build-attempt 0
assert_failure package-parse-mismatch 'cannot prepare package manifest'

run_case package-internal-match 1
assert_count package-internal-match augment 1
assert_count package-internal-match build-attempt 0
assert_failure package-internal-match 'cannot prepare package manifest'

# Use identical diagnostic data for authored input and an emitted artifact.
warning_case=$scratch/warning-case
reports=$scratch/reports
# shellcheck disable=SC1091
. "$REPO_ROOT/ci/infra/python.sh"
KIO_TEST_WARNING_PYTHON=$(command -v "$CI_PYTHON")
export KIO_TEST_WARNING_PYTHON
checker=$REPO_ROOT/ci/infra/corpus-warnings.py
mkdir "$warning_case" "$reports"
record='{"root":".","package":"sample","warnings":[{"path":"sample.kio","kind":"LocalBinding","span":{"start":4,"end":5}}],"operational":{}}'
printf '%s\n' "$record" >"$reports/report.check.authored"
if "$KIO_TEST_WARNING_PYTHON" "$checker" check "$warning_case" "$reports/report.check.authored" 2>/dev/null; then
  printf 'unexpected authored source warning was accepted\n' >&2
  exit 1
fi
# An ignored warning can leave the real compiler successful. Its raw record
# still needs the ordinary authored-warning expectation at the proxy boundary.
proxy=$scratch/warning-proxy
mkdir -p "$proxy/bin" "$proxy/real" "$proxy/infra" "$proxy/reports"
cp "$REPO_ROOT/ci/infra/kio-compiler-proxy.sh" "$proxy/bin/kio"
cp "$checker" "$proxy/infra/corpus-warnings.py"
printf '%s\n' "$proxy/compiler" >"$proxy/real/kio.path"
printf '%s\n' "$proxy/admission" >"$proxy/admission-path"
cat >"$proxy/admission" <<'EOF'
#!/bin/sh
shift 3
exec "$@"
EOF
cat >"$proxy/compiler" <<'EOF'
#!/bin/sh
[ "$KIO_DEBUG_CORPUS_WARNING_SCOPE" = "$KIO_TEST_EXPECTED_SCOPE" ] || exit 81
cp "$KIO_TEST_RAW_WARNING_FIXTURE" "$KIO_DEBUG_CORPUS_WARNING_REPORT"
EOF
chmod +x "$proxy/bin/kio" "$proxy/compiler"
# Backend activation may shadow Python. Warning policy belongs to the
# harness, so even a proxy inside the backend must keep its interpreter.
for command in python python3; do
  printf '#!/bin/sh\nexit 83\n' >"$proxy/bin/$command"
  chmod +x "$proxy/bin/$command"
done
status=0
PATH="$proxy/bin:$PATH" KIO_DEBUG_CORPUS_WARNING_SCOPE=operational-only KIO_TEST_EXPECTED_SCOPE=full \
  KIO_TEST_RAW_WARNING_FIXTURE="$reports/report.check.authored" \
  KIO_TEST_WARNING_DIR="$proxy/reports" KIO_TEST_WARNING_CASE="$warning_case" \
  "$proxy/bin/kio" check --deny-warnings --ignore-warning unused-binding 2>"$proxy/stderr" || status=$?
if [ "$status" -ne 1 ] || ! grep -q 'warning set differs' "$proxy/stderr"; then
  printf 'ignored authored warning bypassed the corpus inventory\n' >&2
  exit 1
fi
mv "$reports/report.check.authored" "$reports/emitted.build.prime"
"$KIO_TEST_WARNING_PYTHON" "$checker" build "$warning_case" "$reports/emitted.build.prime"
printf '%s\n' '{"sample":{"reason":"The fixture tests a named unused binding.","source":[["sample.kio","LocalBinding",4,5]]}}' >"$warning_case/expected.warnings.json"
if "$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false 2>/dev/null; then
  printf 'emitted artifact satisfied an authored warning assertion\n' >&2
  exit 1
fi
printf '%s\n' '{"root":".","package":"sample","warnings":[],"operational":{"signature":true}}' >"$reports/emitted.build.prime"
status=0
KIO_TEST_WARNING_INPUT=emitted-prime KIO_DEBUG_CORPUS_WARNING_SCOPE=full \
  KIO_TEST_EXPECTED_SCOPE=operational-only KIO_TEST_RAW_WARNING_FIXTURE="$reports/emitted.build.prime" \
  KIO_TEST_WARNING_DIR="$proxy/reports" KIO_TEST_WARNING_CASE="$warning_case" \
  "$proxy/bin/kio" build --ignore-warning unused-import --ignore-warning unrecorded-signature-break js 2>"$proxy/stderr" || status=$?
if [ "$status" -ne 1 ] || ! grep -q 'warning set differs' "$proxy/stderr"; then
  printf 'ignored operational warning bypassed the emitted artifact check\n' >&2
  exit 1
fi
if "$KIO_TEST_WARNING_PYTHON" "$checker" build "$warning_case" "$reports/emitted.build.prime" 2>/dev/null; then
  printf 'unexpected operational warning on an emitted artifact was accepted\n' >&2
  exit 1
fi

printf '%s\n' '{"sample":{"reason":"The case changes the sealed contract.","operations":{"check":[{},{"signature":true}]}}}' >"$warning_case/expected.warnings.json"
printf '%s\n' '{"root":".","package":"sample","warnings":[],"operational":{}}' >"$reports/report.check.clean"
"$KIO_TEST_WARNING_PYTHON" "$checker" check "$warning_case" "$reports/report.check.clean"
if "$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false 2>/dev/null; then
  printf 'a missing signature warning was accepted\n' >&2
  exit 1
fi
"$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false --checks-only
printf '%s\n' 'observed warning mismatch' >"$reports/failed.check.observed"
if "$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false --checks-only 2>"$scratch/checks-only.stderr"; then
  printf 'a checks-only unit ignored a failed compiler invocation\n' >&2
  exit 1
fi
grep -Fq 'observed warning mismatch' "$scratch/checks-only.stderr"
rm "$reports/failed.check.observed"
cp "$reports/emitted.build.prime" "$reports/report.check.stale"
"$KIO_TEST_WARNING_PYTHON" "$checker" check "$warning_case" "$reports/report.check.stale"
"$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false

# A report on another package of the same name cannot stand in for the
# missing source warning in a tracked package, even when it has no manifest.
mkdir "$warning_case/workdir" "$warning_case/other"
printf '%s\n' 'mod tracked;' >"$warning_case/workdir/tracked.kio"
cat >"$warning_case/expected.warnings.json" <<'JSON'
{
  "tracked": {"reason":"The tracked package expects an unused binding.","source":[["tracked.kio","LocalBinding",4,5]]},
  "other/tracked": {"reason":"This package is checked without warnings.","operations":{"check":{}}}
}
JSON
printf '%s\n' "$warning_case/workdir" >"$reports/invalid.check.tracked"
"$KIO_TEST_WARNING_PYTHON" -c 'import json, sys; print(json.dumps(dict(root=sys.argv[1], package="tracked", warnings=[], operational={})))' \
  "$warning_case/other" >"$reports/report.check.other"
(cd "$scratch" && "$KIO_TEST_WARNING_PYTHON" "$checker" check warning-case "$reports/report.check.other")
if "$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false --checks-only 2>"$scratch/checks-only.stderr"; then
  printf 'a missing tracked source warning was accepted\n' >&2
  exit 1
fi
grep -Fq 'unexercised warning expectation for tracked' "$scratch/checks-only.stderr"

# The generated package is only required when the case script is selected.
touch "$warning_case/run.sh"
printf '%s\n' '{"generated":{"reason":"The case script assembles the package.","source":[["main.kio","LocalBinding",4,5]],"created_by_script":true}}' >"$warning_case/expected.warnings.json"
"$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false --checks-only
if "$KIO_TEST_WARNING_PYTHON" "$checker" unit "$warning_case" "$reports" false 2>"$scratch/selected.stderr"; then
  printf 'a selected script omitted its expected source warnings\n' >&2
  exit 1
fi
grep -Fq 'unexercised warning expectation for generated' "$scratch/selected.stderr"

# The checker distinguishes native paths that a display string would merge.
"$KIO_TEST_WARNING_PYTHON" - "$checker" "$scratch" <<'PY'
import errno
import json
import os
from pathlib import Path
import runpy
import sys

checker = runpy.run_path(sys.argv[1])
if os.name == "posix":
    tag = "Unix"
    first, second = (os.fsdecode(b"native-\xfe"), os.fsdecode(b"native-\xff"))

    def encode(path):
        return {tag: list(os.fsencode(path))}
else:
    tag = "Windows"
    first, second = ("native-\ud800", "native-\ud801")

    def encode(path):
        raw = str(path).encode("utf-16-le", errors="surrogatepass")
        return {tag: [int.from_bytes(raw[i:i + 2], "little") for i in range(0, len(raw), 2)]}

assert checker["report_path"]("pkg.kio") == Path("pkg.kio")
for name in first, second:
    source = Path(name) / "pkg.kio"
    assert checker["report_path"](encode(source)) == source
    warning = dict(path=encode(source), kind="LocalBinding", span=dict(start=1, end=2))
    assert checker["source_key"](warning) == [source.as_posix(), "LocalBinding", 1, 2]
try:
    checker["report_path"]({tag: [0x10000]})
except ValueError:
    pass
else:
    raise AssertionError("an invalid native path unit was accepted")

if os.name == "posix":
    warning = dict(path=r"dir\with-backslash/pkg.kio", kind="LocalBinding", span=dict(start=1, end=2))
    assert checker["source_key"](warning)[0] == warning["path"]
    case = Path(sys.argv[2]).resolve() / "native-warning-case"
    reports = Path(sys.argv[2]) / "native-reports"
    reports.mkdir()
    case.mkdir()
    try:
        (case / first).mkdir()
    except OSError as error:
        if error.errno != errno.EILSEQ:
            raise
        # Some filesystems require UTF-8. The byte-level assertions above
        # still cover undecodable paths. Exercise both report sources here.
        first, second = "native-é", "native-ø"
        (case / first).mkdir()
    (case / second).mkdir()
    for name in first, second:
        (case / name / "pkg.pkg.kio").touch()
    record = dict(root=encode(case / first), package="pkg", warnings=[], operational={})
    (reports / "report.check.first").write_text(json.dumps(record) + "\n", encoding="utf-8")
    invalid = reports / "invalid.second"
    invalid.write_bytes(os.fsencode(case / second) + b"\n")
    assert checker["check_unit"](case, reports, "false")
    invalid.write_bytes(os.fsencode(case / first) + b"\n")
    assert not checker["check_unit"](case, reports, "false")
PY

cache_case=$scratch/cache-case
mkdir -p "$cache_case/workdir" "$cache_case/helper"
touch "$cache_case/workdir/sample.pkg.kio" "$cache_case/helper/sample.pkg.kio"
cache_compiler=$scratch/cache-compiler
cat >"$cache_compiler" <<'SH'
#!/bin/sh
set -eu
root=$(pwd -P)
printf '%s: %s\n' "${root##*/}" "$*" >>"$KIO_WARNING_SELFTEST_SCRATCH/warning-check-commands"
if [ "${KIO_WARNING_SELFTEST_DROP_REPORT:-}" != "${root##*/}" ]; then
  "$KIO_TEST_WARNING_PYTHON" -c 'import json, sys; print(json.dumps(dict(root=sys.argv[1], arguments=sys.argv[2:], package="sample", warnings=[], operational={})))' \
    "$root" "$@" >"$KIO_WARNING_SELFTEST_SCRATCH/cache-reports/report.check.${root##*/}"
fi
SH
chmod +x "$cache_compiler"
export KIO_WARNING_SELFTEST_SCRATCH="$scratch"
mkdir "$scratch/cache-reports"
"$KIO_TEST_WARNING_PYTHON" "$checker" unit "$cache_case" "$scratch/cache-reports" "$cache_compiler" --cache-workdir
cat >"$scratch/expected-cache-commands" <<'EOF'
helper: --no-cache check
workdir: check
EOF
diff -u "$scratch/expected-cache-commands" "$scratch/warning-check-commands"

rm "$scratch/cache-reports/report.check.workdir"
if KIO_WARNING_SELFTEST_DROP_REPORT=workdir \
  "$KIO_TEST_WARNING_PYTHON" "$checker" unit "$cache_case" "$scratch/cache-reports" "$cache_compiler" --cache-workdir \
  >"$scratch/missing-report.log" 2>&1; then
  printf 'authored check without a warning report was accepted\n' >&2
  exit 1
fi
grep -q 'successful package check produced no warning report' "$scratch/missing-report.log"

printf '%s\n' '{"sample":{"reason":"The fixture observes the uncached command.","operations":{"--no-cache check":{}}}}' \
  >"$cache_case/expected.warnings.json"
"$KIO_TEST_WARNING_PYTHON" "$checker" unit "$cache_case" "$scratch/cache-reports" "$cache_compiler" --cache-workdir
test "$(tail -n 1 "$scratch/warning-check-commands")" = 'workdir: --no-cache check'

printf 'kio-prime-roundtrip-batching-selftest: ok\n'
