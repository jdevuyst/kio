#!/bin/sh
#
# Host-docs snippet checker.
#
# `kio doc` validates only the `kio` fences in `docs/hosts/<lang>.md`; the
# host-language fences (the `java` / `go` / `swift` / … code a host author
# copies) were validated by nothing. This orchestrator closes that gap.
#
# For each of the eight `docs/hosts/<lang>.md` pages it:
#
#   1. Materializes the page's own Kio example package from its Kiodoc
#      `{file}` / file-backed-harness fences (see `specs/kiodoc.md`), the
#      same file set `kio doc check` assembles.
#   2. `kio build <lang>`s that package into a scratch dir, producing the
#      real emitted facade a host compiles against.
#   3. Extracts and validates the page's host-language code fences at the
#      language's documented level below — a statement-level snippet is
#      wrapped only in the imports / host scaffolding the page itself
#      shows (a documented harness preamble). A fence that fails to
#      validate, or a page whose toolchain is present but that contributes
#      zero validated host fences, fails the run.
#
# Static host consumers compile/type-check against the fresh facade. JS
# fences receive syntax checks, and the complete worked host executes against
# the fresh artifact with asserted output. The harness calls main once more
# and asserts its public Unit result is null, checking the host callback result
# without modifying the displayed program; both calls must print the greeting.
#
# A few structural-shape fences (Go / Swift sum matching) illustrate a
# value shape the tiny greeter example package does not contain. They are
# validated for host-language well-formedness against a self-contained
# harness that supplies the illustrated stable aliases, constructors, and
# cases, because there is no greeter facade symbol for them to drift against.
#
# The ts.md `.d.ts` shape-illustration fence is likewise compiled
# standalone (a self-contained `.d.ts` re-declaring the facade surface to
# show its shape) rather than against the emitted greeter.d.ts; its
# facade-symbol drift is already covered by the page's other host fences,
# which do compile against the freshly-built typed skin.
#
# The python page carries a typed stub package (out/python/src/greeter/). A python
# facade-importing fence gets strict Pyright checking against the fresh stub,
# except the one complete dynamic SimpleNamespace host in the worked example:
# it receives syntax checking and executes with asserted greeting output.
# The unique complete typed host also executes with the same output assertion;
# stub-only imports stay out of runtime. Both selections fail closed. Other
# Python fragments receive syntax checks. The callback fence is strict-checked
# and executed against its own freshly emitted package.
#
# The contacts example builds a separate package from the Kio source shown on
# the page. Its host program must print the contact details and the missing
# contact message. Both results are checked against the same expected output.
# The Python contacts client also checks strictly against the generated stub.
#
# The Haskell worked host builds as an ordinary Cabal project using the page's
# own cabal.project and host manifest fences. It links only exposed library
# modules and executes with asserted greeting output and its Box round trip.
#
# `kio` is built from `kio-rs/` and snapshotted into an orchestrator-owned
# temp path, so a concurrent `cargo build` in another bucket cannot
# rewrite `target/debug/kio` mid-run (see `ai/topics/local-ci.md`). Each
# host compiler is pointed at an orchestrator-owned cache/output dir.
#
# A page's host-language toolchain may be absent on a partial-toolchain
# CI shard; that page's host-fence validation is then skipped and reported
# (the kio build still runs). Missing JS / TS / Python / Rust tools or Pyright
# fail before package builds. A full local toolchain
# validates all eight.
#
# POSIX sh only.

set -eu

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)

# shellcheck disable=SC1091
. "$SCRIPT_DIR/lib/common.sh"

usage() {
  cat <<EOF
Usage: sh $0 [<lang>...]

Validate the host-language code fences in docs/hosts/<lang>.md by
building each page's Kio example package, checking syntax or types as
appropriate, and executing the JavaScript, Python and Haskell worked hosts
against their facades.

With no arguments, every page is checked. Positional <lang> arguments
(java go rust swift haskell ts js python) restrict the run to those
pages.
EOF
}

PAGES="java go rust swift haskell ts js python"
want=""
while [ $# -gt 0 ]; do
  case "$1" in
    -h|--help) usage; exit 0 ;;
    java|go|rust|swift|haskell|ts|js|python) want="$want $1" ;;
    *) printf 'error: unknown argument: %s\n' "$1" >&2; exit 2 ;;
  esac
  shift
done
[ -n "$want" ] && PAGES="$want"

resolve_tsc() {
  if command -v tsc >/dev/null 2>&1; then printf 'tsc'
  elif command -v npx >/dev/null 2>&1 && npx --no-install tsc --version >/dev/null 2>&1; then printf 'npx --no-install tsc'
  else printf ''; fi
}
resolve_pyright() {
  # Resolve the mise pin before entering scratch directories outside its config.
  if command -v mise >/dev/null 2>&1 && _pr=$(cd "$REPO_ROOT" && mise which pyright 2>/dev/null) && [ -n "$_pr" ]; then printf '%s' "$_pr"
  elif command -v pyright >/dev/null 2>&1; then printf 'pyright'
  elif command -v npx >/dev/null 2>&1 && npx --no-install pyright --version >/dev/null 2>&1; then printf 'npx --no-install pyright'
  else printf ''; fi
}
lang_tool() {
  case "$1" in
    java) printf 'javac' ;; go) printf 'go' ;; rust) printf 'rustc' ;;
    swift) printf 'swiftc' ;;
    haskell)
      if command -v ghc >/dev/null 2>&1; then printf 'cabal'; else printf 'ghc'; fi
      ;;
    ts) resolve_tsc ;;
    js) printf 'node' ;; python) printf 'python3' ;;
  esac
}
required_page() {
  case "$1" in js|ts|python|rust) return 0 ;; *) return 1 ;; esac
}
for page in $PAGES; do
  required_page "$page" || continue
  tool=$(lang_tool "$page")
  if [ -z "$tool" ] || ! command -v "${tool%% *}" >/dev/null 2>&1; then
    printf 'FAIL %s: required host toolchain %s not installed\n' "$page" "${tool:-tsc}" >&2
    exit 1
  fi
  if [ "$page" = python ]; then
    PYRIGHT=$(resolve_pyright)
    if [ -z "$PYRIGHT" ] || ! command -v "${PYRIGHT%% *}" >/dev/null 2>&1; then
      printf 'FAIL python: required typed-fence checker pyright not installed\n' >&2
      exit 1
    fi
  fi
done

if [ "${KIO_CI_SCHEDULE:-}" != DISABLE ] &&
   [ -z "${KIO_CI_SCHEDULER_BIN:-}" ]; then
  KIO_CI_SCHEDULER_BIN=$(sh "$REPO_ROOT/ci/schedule.sh" --prepare) || exit $?
  export KIO_CI_SCHEDULER_BIN
fi

# ---------------------------------------------------------------------------
# Build kio and snapshot the binary into an orchestrator-owned temp path.
# ---------------------------------------------------------------------------
WORK=$(mktemp -d)
# shellcheck disable=SC2317 # Invoked by the EXIT trap below.
cleanup_host_docs_snippets() {
  cleanup_status=$?
  trap '' HUP INT TERM
  trap - EXIT
  rm -rf "$WORK"
  exit "$cleanup_status"
}
trap cleanup_host_docs_snippets EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
KIO="$WORK/bin/kio"
mkdir -p "$WORK/bin"
export ORCHESTRATOR_TMP="$WORK"
build_corpus_tool_binary \
  kio-lsp-cli "$REPO_ROOT/kio-rs" kio "$KIO" --all-features --bins

EXTRACT_AWK="$WORK/extract.awk"
HOSTFENCES_AWK="$WORK/hostfences.awk"

cat > "$EXTRACT_AWK" <<'AWK'
# Extract the buildable Kio package files from a Kiodoc page's fences.
# A build fence is a `kio` fence carrying `{file}` (no harness=) or an
# `{@name ...}` harness reference (its body is a complete module). The
# `{harness=...}` declaration, `{variant=...}` and `{ignore}` fences are
# display / template only and are skipped. Visible and hidden fences
# both count (build fences sit at column 0). Each build fence body is
# written to raw/raw_<n>; a `raw_<n><TAB><inferred-path>` line is printed.
function classify(attrs,   a) {
  a = attrs
  if (a ~ /harness=/) return "skip"
  if (a ~ /@/) return "build"
  if (a ~ /(^|[ \t{])file([ \t}]|$)/) return "build"
  return "skip"
}
function infer_path(   i, line) {
  for (i = 0; i < n; i++) {
    line = body[i]
    sub(/^[ \t]+/, "", line)
    if (line == "" || line ~ /^\/\//) continue
    if (line ~ /^mod[ \t]/) { sub(/^mod[ \t]+/, "", line); sub(/[ \t]*;.*$/, "", line); return line ".kio" }
    if (line ~ /^pkg[ \t]/) { sub(/^pkg[ \t]+/, "", line); sub(/[ \t]*;.*$/, "", line); return line ".pkg.kio" }
    return ""
  }
  return ""
}
function flush(   i, f, path) {
  if (kind == "build") {
    path = infer_path()
    if (path == "") { printf("extract: build fence with no Kio file header (line %d)\n", startln) > "/dev/stderr"; errors++ }
    else { seq++; f = raw "/raw_" seq; for (i = 0; i < n; i++) print body[i] > f; close(f); print "raw_" seq "\t" path }
  }
  instate = 0; kind = ""; n = 0
}
BEGIN { instate = 0; seq = 0; errors = 0 }
instate == 1 { if ($0 ~ /^```[ \t]*$/) { flush(); next } body[n++] = $0; next }
instate == 2 { if ($0 ~ /^-->[ \t]*$/) { flush(); next } body[n++] = $0; next }
/^```kio([ \t]|{|$)/ { attrs = $0; sub(/^```kio[ \t]*/, "", attrs); kind = classify(attrs); instate = 1; n = 0; startln = NR; next }
/^<!--kio([ \t]|{)/ { attrs = $0; sub(/^<!--kio[ \t]*/, "", attrs); kind = classify(attrs); instate = 2; n = 0; startln = NR; next }
END { if (errors > 0) exit 3 }
AWK

cat > "$HOSTFENCES_AWK" <<'AWK'
# Extract every fenced block whose info string is exactly <tag> into
# raw/host_<n> (1-based, document order), one path per block to stdout.
# List-indented fences are dedented by the opening indent.
BEGIN { n = 0; contacts_n = 0; instate = 0 }
instate == 1 {
  if ($0 ~ /^[ \t]*```[ \t]*$/) { close(f); instate = 0; next }
  line = $0
  if (indent > 0) sub("^ {0," indent "}", "", line)
  print line > f
  next
}
contacts != "" && /^<!-- contacts-host -->$/ { contact_next = 1; next }
contact_next && /^[ \t]*$/ { next }
{
  if ($0 ~ ("^[ \t]*```" tag "[ \t]*$")) {
    match($0, /^[ \t]*/); indent = RLENGTH; instate = 1
    if (contact_next) {
      f = contacts "/host_" ++contacts_n; contact_next = 0
    } else {
      f = raw "/host_" ++n; print f
    }
  } else if (contact_next) exit 1
}
END { if (instate || contact_next) exit 1 }
AWK

run_compiler() {
  sh "$REPO_ROOT/ci/schedule.sh" --resource compiler -- "$@"
}

# report_fail <lang> <fence-file> <log-file>
report_fail() {
  printf 'FAIL %s: host fence did not validate:\n' "$1" >&2
  printf '  ----- fence -----\n' >&2; sed 's/^/  | /' "$2" >&2
  printf '  ----- compiler output -----\n' >&2; sed 's/^/  /' "$3" >&2
}

# first_code_line <file>: first non-blank, non-comment (// or #) line.
first_code_line() { grep -vE '^[[:space:]]*(//|#|$)' "$1" | head -1; }

# ===========================================================================
# Per-language host-fence validators. Each: <hraw> <nfences> <artifact> <cw>.
# Writes the validated fence count to <cw>/validated. Returns non-zero if a
# fence failed its validation.
# ===========================================================================

compile_syntax() { # <hraw> <nfences> <cw> <lang> <ext> <cmd...>
  hraw=$1; nf=$2; cw=$3; lang=$4; ext=$5; shift 5
  v=0; i=1
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    cp "$f" "$cw/snippet.$ext"
    if "$@" "$cw/snippet.$ext" >"$cw/log" 2>&1; then v=$((v + 1)); else
      report_fail "$lang" "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
  done
  printf '%s\n' "$v" > "$cw/validated"; return 0
}

compile_js() {
  hraw=$1; nf=$2; art=$3; cw=$4
  compile_syntax "$hraw" "$nf" "$cw" js mjs node --check || return 1
  mkdir -p "$cw/out/js"
  cp -R "$art"/. "$cw/out/js/"
  printf '{ "type": "module" }\n' > "$cw/package.json"
  printf 'hello from kio\nhello from kio\n' > "$cw/expected"
  executed=0; i=1
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    if grep -q '^import .*createGreeter' "$f" && grep -q '^pkg.greeter.main.main();' "$f"; then
      { cat "$f"
        printf '\nif (pkg.greeter.main.main() !== null) throw new Error("main must return Unit as null");\n'
      } > "$cw/worked.mjs"
      if ! ( cd "$cw" && node worked.mjs ) >"$cw/stdout" 2>"$cw/log"; then
        report_fail js "$f" "$cw/log"; return 1
      fi
      if ! cmp -s "$cw/expected" "$cw/stdout"; then
        printf 'FAIL js: worked host and Unit-check invocation must each print hello from kio\n' >&2
        sed 's/^/  /' "$cw/stdout" >&2
        return 1
      fi
      executed=$((executed + 1))
    fi
  done
  [ "$executed" = 1 ] || { printf 'FAIL js: expected one executable worked host, found %s\n' "$executed" >&2; return 1; }
}

compile_python_callback() {
  callback_fence=$1; callback_work=$2
  mkdir -p "$callback_work"
  if ! awk '
    /^<!-- callback-source -->$/ { if (seen++) exit 2; next_fence = 1; next }
    next_fence && /^```kio[[:space:]]+\{variant=module\}[[:space:]]*$/ { in_source = 1; next_fence = 0; next }
    in_source && /^```[[:space:]]*$/ { in_source = 0; complete++; next }
    in_source { print }
    END { if (seen != 1 || complete != 1 || in_source) exit 1 }
  ' "$REPO_ROOT/docs/hosts/python.md" > "$callback_work/api.kio"; then
    printf 'FAIL python: expected one callback source fence\n' >&2
    return 1
  fi
  cat > "$callback_work/callback_probe.pkg.kio" <<'CALLBACK'
pkg callback_probe;
build {
  target python { out "out/python/"; baseline v3_10 }
}
bridge { api }
CALLBACK
  cat > "$callback_work/pyrightconfig.json" <<'PYRIGHT'
{ "typeCheckingMode": "strict", "pythonVersion": "3.10", "extraPaths": ["out/python/src"] }
PYRIGHT
  cp "$callback_fence" "$callback_work/consumer.py"
  if ! (cd "$callback_work" &&
        run_compiler "$KIO" build python &&
        $PYRIGHT --project pyrightconfig.json consumer.py &&
        PYTHONPATH=out/python/src python3 -B consumer.py) > "$callback_work/log" 2>&1; then
    report_fail python "$callback_fence" "$callback_work/log"
    return 1
  fi
}

compile_python() {
  hraw=$1; nf=$2; art=$3; cw=$4
  PYRIGHT=$(resolve_pyright)
  [ -n "$PYRIGHT" ] || { printf 'FAIL python: required pyright unavailable\n' >&2; return 1; }
  printf 'hello from kio\n' > "$cw/expected"
  executed=0; dynamic_executed=0; callback_executed=0; v=0; i=1
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    cp "$f" "$cw/snippet.py"
    if ! python3 -m py_compile "$cw/snippet.py" >"$cw/log" 2>&1; then
      report_fail python "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
    if grep -qE '^from callback_probe import ' "$f"; then
      if ! compile_python_callback "$f" "$cw/callback"; then
        printf '%s\n' "$v" > "$cw/validated"
        return 1
      fi
      callback_executed=$((callback_executed + 1))
    fi
    # The worked dynamic host deliberately uses SimpleNamespace, which is not
    # statically typed as the host protocol. Select its complete fence and run
    # it; every other facade import still gets strict type checking below.
    dynamic_host=0
    if grep -qx 'host = types.SimpleNamespace(' "$f" &&
       grep -qx 'pkg = mod.create_greeter(host)' "$f"; then
      dynamic_host=1
      d="$cw/dynamic"; rm -rf "$d"; mkdir -p "$d"
      cp -R "$art"/. "$d/"
      cp "$f" "$d/snippet.py"
      if ! (cd "$d" && PYTHONPATH="$d/src" python3 -B snippet.py) >"$cw/stdout" 2>"$cw/log"; then
        report_fail python "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1
      fi
      if ! cmp -s "$cw/expected" "$cw/stdout"; then
        printf 'FAIL python: dynamic host must print hello from kio\n' >&2; return 1
      fi
      dynamic_executed=$((dynamic_executed + 1))
    fi
    # A fence that uses the typed facade additionally gets a strict
    # pyright pass against the freshly-built stub package (the greeter/
    # typed view accompanies the runtime package), so a stub-symbol drift the
    # page still spells the old way fails here. Strict mode + the
    # backend's target version mirror ci/checks/per-case/pyright-strict.sh.
    if grep -qE '^[[:space:]]*(from[[:space:]]+greeter([.[:space:]])|import[[:space:]]+greeter([[:space:]]|$))' "$f" && [ "$dynamic_host" -eq 0 ]; then
      d="$cw/typed"; rm -rf "$d"; mkdir -p "$d"
      cp -R "$art"/. "$d/"
      cp "$f" "$d/snippet.py"
      # A standalone import fragment has no later use in its own fence.
      if [ "$(wc -l < "$f")" -eq 1 ] && grep -qx 'import greeter as mod' "$f"; then
        printf '\n_ = mod\n' >> "$d/snippet.py"
      fi
      printf '{ "typeCheckingMode": "strict", "pythonVersion": "3.10", "extraPaths": ["src"] }\n' > "$d/pyrightconfig.json"
      # pyright roots config discovery and local-module resolution at its
      # cwd, so run from inside the typed dir (as pyright-strict.sh does).
      if ! ( cd "$d" && $PYRIGHT snippet.py ) >"$cw/log" 2>&1; then
        printf 'FAIL python: typed host fence failed strict pyright against the built stub:\n' >&2
        printf '  ----- fence -----\n' >&2; sed 's/^/  | /' "$f" >&2
        printf '  ----- pyright output -----\n' >&2; sed 's/^/  /' "$cw/log" >&2
        printf '%s\n' "$v" > "$cw/validated"; return 1
      fi
      # The complete typed-host example, not import/load fragments elsewhere
      # on the page. Requiring exactly one prevents a moved or removed example
      # from silently losing runtime coverage.
      if grep -q '^def run(host:' "$f" && grep -q '^run(Host())$' "$f"; then
        if ! ( cd "$d" && PYTHONPATH="$d/src" python3 -B snippet.py ) >"$cw/stdout" 2>"$cw/log"; then
          report_fail python "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1
        fi
        if ! cmp -s "$cw/expected" "$cw/stdout"; then
          printf 'FAIL python: typed host must print hello from kio\n' >&2
          sed 's/^/  /' "$cw/stdout" >&2
          printf '%s\n' "$v" > "$cw/validated"; return 1
        fi
        executed=$((executed + 1))
      fi
    fi
    v=$((v + 1))
  done
  printf '%s\n' "$v" > "$cw/validated"
  [ "$executed" = 1 ] || { printf 'FAIL python: expected one executable typed host, found %s\n' "$executed" >&2; return 1; }
  [ "$dynamic_executed" = 1 ] || { printf 'FAIL python: expected one executable dynamic host, found %s\n' "$dynamic_executed" >&2; return 1; }
  [ "$callback_executed" = 1 ] || { printf 'FAIL python: expected one executed callback host, found %s\n' "$callback_executed" >&2; return 1; }
  return 0
}

compile_rust() {
  hraw=$1; nf=$2; art=$3; cw=$4
  if ! run_compiler rustc "$art/src/lib.rs" --crate-type=rlib \
       --crate-name=greeter --edition=2024 -C debuginfo=0 --out-dir "$cw" \
       >"$cw/rlib.log" 2>&1; then
    printf 'FAIL rust: emitted crate did not compile to rlib:\n' >&2; sed 's/^/  /' "$cw/rlib.log" >&2
    printf '0\n' > "$cw/validated"; return 1
  fi
  rlib="$cw/libgreeter.rlib"
  v=0; i=1
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    if grep -q 'fn main' "$f"; then                       # complete program
      cp "$f" "$cw/d.rs"; ct=bin
    elif grep -qE '^(let[[:space:]]|assert(_eq|_ne)?!)' "$f"; then
      ct=statements                                        # imports followed by statements
    else
      case "$(first_code_line "$f")" in
        use\ *|impl\ *|struct\ *|enum\ *|trait\ *|pub\ *|fn\ *|type\ *|const\ *|mod\ *|"#["*)
          cp "$f" "$cw/d.rs"; ct=lib ;;                    # top-level items
        *) ct=statements ;;
      esac
    fi
    if [ "$ct" = statements ]; then
      { printf 'use greeter::host::greeter::Host;\n#[derive(Clone)] struct MyHost;\n'
        printf 'impl Host for MyHost { type String = String; fn print(&self, s: Self::String) { let _ = s; } }\n'
        printf 'fn main() {\n'
        grep -q 'let pkg' "$f" || printf 'let pkg = greeter::create_greeter(MyHost);\nlet _ = &pkg;\n'
        cat "$f"; printf '\n}\n'; } > "$cw/d.rs"; ct=bin
    fi
    if run_compiler rustc "$cw/d.rs" --extern greeter="$rlib" \
         --edition=2024 -C debuginfo=0 --crate-type=$ct --emit=metadata \
         --out-dir "$cw" >"$cw/log" 2>&1; then v=$((v + 1))
    else report_fail rust "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
  done
  printf '%s\n' "$v" > "$cw/validated"; return 0
}

compile_go() {
  hraw=$1; nf=$2; art=$3; cw=$4
  # Scratch two-module layout: the generated module and its independent host.
  mkdir -p "$cw/greeter" "$cw/host"
  cp "$art"/*.go "$cw/greeter/"
  cp "$art/go.mod" "$cw/greeter/go.mod"
  printf 'module ffihost\n\ngo 1.27\n\nrequire kio/pkg-greeter v0.0.0\n\nreplace kio/pkg-greeter => ../greeter\n' > "$cw/host/go.mod"
  export GOFLAGS=-mod=mod GOPROXY=off GO111MODULE=on GOENV=off GOEXPERIMENT='' GOTOOLCHAIN=local
  export TEST_TELEMETRY_DIR="$cw/.telemetry"
  export GOCACHE="$cw/gocache" GOMODCACHE="$cw/gomodcache"
  go_build() {
    ( cd "$cw/host" && run_compiler go build . ) >"$cw/log" 2>&1
  }
  v=0; i=1; frags=""
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    if grep -qE '(Pair|Choice)Result' "$f"; then    # structural illustration
      go_illustration "$f" "$cw" || { report_fail go "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; }
      v=$((v + 1))
    elif grep -q 'func main' "$f"; then                   # complete program
      cp "$f" "$cw/host/main.go"
      if go_build; then v=$((v + 1)); else report_fail go "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
    else frags="$frags $f"; fi
  done
  if [ -n "$frags" ]; then                                # accumulate walkthrough
    # shellcheck disable=SC2086 # $frags is a deliberate word-split file list
    assemble_go $frags > "$cw/host/main.go"
    if go_build; then for f in $frags; do v=$((v + 1)); done
    else report_fail go "$cw/host/main.go" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
  fi
  printf '%s\n' "$v" > "$cw/validated"; return 0
}
assemble_go() {
  tops=""; stmts=""
  for f in "$@"; do
    if grep -qE '^[[:space:]]*(package|import|func|type|var|const)[[:space:]]' "$f"; then tops="$tops $f"; else stmts="$stmts $f"; fi
  done
  # shellcheck disable=SC2086 # $tops is a deliberate word-split file list
  grep -qhE '^[[:space:]]*package[[:space:]]' $tops 2>/dev/null || printf 'package main\n\n'
  for f in $tops; do cat "$f"; printf '\n'; done
  printf 'func main() {\n'
  for f in $stmts; do cat "$f"; printf '\n'; done
  printf '}\n'
}
go_illustration() { # <fence> <cw> : validate the exact product/sum alias API
  f=$1; cw=$2; d="$cw/illus"; rm -rf "$d"; mkdir -p "$d/greeter"
  printf 'module greeter\n\ngo 1.27\n' > "$d/greeter/go.mod"
  printf '%s\n' 'package greeter

type Product[T0, T1 any] struct {
	F0 T0
	F1 T1
}

type PairResult = Product[int32, string]

type kioCase interface {
	kioCaseMarker()
}

type kioRow[R any] interface {
	zeroCase(R) kioCase
}

type KioSum[R kioRow[R]] struct {
	stored kioCase
}

func (value KioSum[R]) Case() kioCase {
	if value.stored != nil {
		return value.stored
	}
	var row R
	return row.zeroCase(row)
}

type choiceRow struct{}

func (choiceRow) zeroCase(choiceRow) kioCase {
	return choiceCase0{}
}

type ChoiceResult = KioSum[choiceRow]

type ChoiceResultCase1 = interface {
	kioCase
	Value() string
}

type choiceCase0 struct {
	value string
}

func (choiceCase0) kioCaseMarker() {}

func (value choiceCase0) Value() string {
	return value.value
}

func NewChoiceResultCase1(value string) ChoiceResult {
	return KioSum[choiceRow]{stored: choiceCase0{value: value}}
}

type ChoiceResultCase2 = interface {
	kioCase
	Value() int32
}

type choiceCase1 struct {
	value int32
}

func (choiceCase1) kioCaseMarker() {}

func (value choiceCase1) Value() int32 {
	return value.value
}

func NewChoiceResultCase2(value int32) ChoiceResult {
	return KioSum[choiceRow]{stored: choiceCase1{value: value}}
}' > "$d/greeter/shapes.go"
  printf 'module ffi_illus\n\ngo 1.27\n\nrequire greeter v0.0.0\n\nreplace greeter => ./greeter\n' > "$d/go.mod"
  { printf 'package main\n\nimport "greeter"\n\nfunc use(x any) { _ = x }\n\nfunc main() {\n'; cat "$f"; printf '}\n'; } > "$d/main.go"
  ( cd "$d" && run_compiler go build . ) >"$cw/log" 2>&1
}

compile_java() {
  hraw=$1; nf=$2; art=$3; cw=$4
  mkdir -p "$cw/greeter" "$cw/classes"
  cp "$art/greeter"/*.java "$cw/greeter/"
  javac_it() {
    ( cd "$cw" && run_compiler javac -d classes greeter/*.java "$1" ) \
      >"$cw/log" 2>&1
  }
  v=0; i=1; frags=""
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    if grep -qE '(static[[:space:]]+)?void[[:space:]]+main[[:space:]]*\(' "$f"; then   # complete program
      pub=$(grep -oE 'public[[:space:]]+(final[[:space:]]+)?class[[:space:]]+[A-Za-z_][A-Za-z0-9_]*' "$f" | grep -oE '[A-Za-z_][A-Za-z0-9_]*$' | head -1)
      pub=${pub:-Main}; cp "$f" "$cw/$pub.java"
      if javac_it "$cw/$pub.java"; then v=$((v + 1)); else report_fail java "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
    else frags="$frags $f"; fi   # host-impl class + instantiate steps → one walkthrough
  done
  if [ -n "$frags" ]; then
    # shellcheck disable=SC2086 # $frags is a deliberate word-split file list
    assemble_java $frags > "$cw/__W.java"
    if javac_it "$cw/__W.java"; then for f in $frags; do v=$((v + 1)); done
    else report_fail java "$cw/__W.java" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
  fi
  printf '%s\n' "$v" > "$cw/validated"; return 0
}
assemble_java() {
  for f in "$@"; do grep -E '^[[:space:]]*import[[:space:]]' "$f"; done | sort -u
  for f in "$@"; do grep -qE '(^|[[:space:]])(class|interface|enum)[[:space:]]' "$f" && { grep -vE '^[[:space:]]*import[[:space:]]' "$f"; printf '\n'; }; done
  printf 'public class __W {\n  public static void main(String[] __a) {\n'
  for f in "$@"; do grep -qE '(^|[[:space:]])(class|interface|enum)[[:space:]]' "$f" || { grep -vE '^[[:space:]]*import[[:space:]]' "$f"; printf '\n'; }; done
  printf '  }\n}\n'
}

compile_swift() {
  hraw=$1; nf=$2; art=$3; cw=$4
  mod=$(head -1 "$art/pkg.swift" | sed 's|^//[[:space:]]*kio-swift-module:[[:space:]]*||')
  [ -n "$mod" ] || mod=Greeter
  mkdir -p "$cw/mc"
  if ! run_compiler swiftc -emit-module -module-name "$mod" \
       -emit-module-path "$cw/$mod.swiftmodule" -module-cache-path "$cw/mc" \
       "$art"/pkg.swift "$art"/host.swift "$art"/shapes.swift \
       "$art"/ffi.swift "$art"/kio_runtime.swift >"$cw/mod.log" 2>&1; then
    printf 'FAIL swift: emitted module did not build:\n' >&2; sed 's/^/  /' "$cw/mod.log" >&2
    printf '0\n' > "$cw/validated"; return 1
  fi
  sc() {
    run_compiler swiftc -typecheck -I "$cw" -module-name hostcheck \
      -module-cache-path "$cw/mc" "$1" >"$cw/log" 2>&1
  }
  v=0; i=1; frags=""
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    if grep -q 'switch result' "$f"; then                 # structural illustration
      { printf 'enum __Sum { case _0(Swift.String); case _1(Swift.Int) }\nfunc use<T>(_ x: T) {}\nlet result: __Sum = ._0("x")\n'; cat "$f"; } > "$cw/i.swift"
      if sc "$cw/i.swift"; then v=$((v + 1)); else report_fail swift "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
    elif grep -q 'struct ' "$f" && grep -q 'Greeter[.]create' "$f"; then   # complete program
      cp "$f" "$cw/p.swift"
      if sc "$cw/p.swift"; then v=$((v + 1)); else report_fail swift "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
    else frags="$frags $f"; fi
  done
  if [ -n "$frags" ]; then
    : > "$cw/w.swift"; for f in $frags; do cat "$f" >> "$cw/w.swift"; printf '\n' >> "$cw/w.swift"; done
    if sc "$cw/w.swift"; then for f in $frags; do v=$((v + 1)); done
    else report_fail swift "$cw/w.swift" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
  fi
  printf '%s\n' "$v" > "$cw/validated"; return 0
}

compile_haskell() {
  hraw=$1; nf=$2; art=$3; cw=$4
  if ! command -v cabal >/dev/null 2>&1; then
    printf 'FAIL haskell: GHC is present but cabal is unavailable\n' >&2
    printf '0\n' > "$cw/validated"; return 1
  fi
  project="$cw/project"
  mkdir -p "$project/out/haskell" "$project/host/app" "$cw/cabal-fences"
  cp -R "$art/." "$project/out/haskell/"
  awk -v raw="$cw/cabal-fences" -v tag=text -f "$HOSTFENCES_AWK" "$pagemd" \
    > "$cw/cabal-list"
  # Other text fences show file trees; only complete Cabal files are materialized.
  project_count=0; manifest_count=0
  while IFS= read -r fence; do
    if grep -q '^packages:' "$fence"; then
      cp "$fence" "$project/cabal.project"
      project_count=$((project_count + 1))
    elif grep -q '^cabal-version:' "$fence"; then
      cp "$fence" "$project/host/host.cabal"
      manifest_count=$((manifest_count + 1))
    fi
  done < "$cw/cabal-list"
  if [ "$project_count" != 1 ] || [ "$manifest_count" != 1 ]; then
    printf 'FAIL haskell: expected one project and one host Cabal manifest\n' >&2
    printf '0\n' > "$cw/validated"; return 1
  fi
  # Dependencies are the emitted local library and installed base/text.
  # The displayed project stays unchanged; this local setting keeps CI offline.
  printf 'active-repositories: :none\n' > "$project/cabal.project.local"
  v=0; i=1
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    cp "$f" "$project/host/app/Main.hs"
    if ! ( cd "$project" && run_compiler cabal v2-build --offline exe:greeter-host ) \
         >"$cw/log" 2>&1; then
      report_fail haskell "$f" "$cw/log"
      printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
    if ! binary=$(cd "$project" && cabal list-bin --offline exe:greeter-host 2>"$cw/bin.log"); then
      report_fail haskell "$f" "$cw/bin.log"
      printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
    if ! "$binary" >"$cw/runtime.log" 2>"$cw/runtime.err"; then
      cat "$cw/runtime.err" >> "$cw/runtime.log"
      report_fail haskell "$f" "$cw/runtime.log"
      printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
    if [ -s "$cw/runtime.err" ]; then
      report_fail haskell "$f" "$cw/runtime.err"
      printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
    printf 'hello\n' > "$cw/expected-output"
    if ! cmp -s "$cw/expected-output" "$cw/runtime.log"; then
      report_fail haskell "$f" "$cw/runtime.log"
      printf '%s\n' "$v" > "$cw/validated"; return 1
    fi
    v=$((v + 1))
  done
  printf '%s\n' "$v" > "$cw/validated"; return 0
}

compile_ts() {
  hraw=$1; nf=$2; art=$3; cw=$4
  TSC=$(resolve_tsc)
  # Mirror the emitted tree under out/ts/ so the page's own
  # `import './out/ts/greeter.js'` resolves the typed skin, and add a
  # documented harness preamble: the Node `process` global the page
  # assumes ("A Node host runs it").
  mkdir -p "$cw/out/ts"
  cp "$art"/*.js "$art"/*.d.ts "$cw/out/ts/" 2>/dev/null || true
  printf 'declare const process: { stdout: { write(s: string): unknown } };\n' > "$cw/__harness.d.ts"
  tsc_it() { ( cd "$cw" && $TSC --strict --noEmit "$@" ) >"$cw/log" 2>&1; }
  v=0; i=1; frags=""
  while [ "$i" -le "$nf" ]; do
    f="$hraw/host_$i"; i=$((i + 1))
    if grep -q 'export interface' "$f" && grep -q 'export function createGreeter' "$f"; then   # .d.ts shape illustration
      cp "$f" "$cw/skin.d.ts"
      if tsc_it skin.d.ts; then v=$((v + 1)); else report_fail ts "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
    elif grep -qE 'createGreeter\(host\)' "$f" && grep -q 'import ' "$f"; then                  # complete program
      cp "$f" "$cw/p.ts"
      if tsc_it __harness.d.ts p.ts; then v=$((v + 1)); else report_fail ts "$f" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
    else frags="$frags $f"; fi
  done
  if [ -n "$frags" ]; then
    { # If no fragment imports the facade, add the import the page shows.
      # shellcheck disable=SC2086 # $frags is a deliberate word-split file list
      grep -hqE "^import .*greeter\.js" $frags || printf "import { createGreeter, Greeter, GreeterHost } from './out/ts/greeter.js';\n"
      for f in $frags; do cat "$f"; printf '\n'; done
    } > "$cw/w.ts"
    if tsc_it __harness.d.ts w.ts; then for f in $frags; do v=$((v + 1)); done
    else report_fail ts "$cw/w.ts" "$cw/log"; printf '%s\n' "$v" > "$cw/validated"; return 1; fi
  fi
  printf '%s\n' "$v" > "$cw/validated"; return 0
}

# TypeScript checks the contacts client before Node runs it.
compile_contacts_ts() {
  source=$1; art=$2; cw=$3
  TSC=$(resolve_tsc)
  mkdir -p "$cw/out/ts"
  cp "$art"/*.js "$art"/*.d.ts "$art"/package.json "$cw/out/ts/"
  printf '{ "type": "module" }\n' > "$cw/package.json"
  cp "$source" "$cw/host.ts"
  if ! ( cd "$cw" && $TSC --strict --target es2020 --module nodenext --moduleResolution nodenext host.ts ) > "$cw/log" 2>&1; then
    report_fail ts "$source" "$cw/log"; return 1
  fi
  if ! ( cd "$cw" && node host.js ) > "$cw/stdout" 2> "$cw/log"; then
    report_fail ts "$source" "$cw/log"; return 1
  fi
}

# The complete native hosts use only the generated package's public API.
compile_contacts_native() {
  contact_lang=$1; contact_source=$2; contact_art=$3; contact_cw=$4
  case "$contact_lang" in
    js)
      mkdir -p "$contact_cw/out/js"
      cp -R "$contact_art"/. "$contact_cw/out/js/"
      cp "$contact_source" "$contact_cw/host.mjs"
      ( cd "$contact_cw" && node host.mjs ) > "$contact_cw/stdout" 2> "$contact_cw/log" || return 1 ;;
    python)
      mkdir -p "$contact_cw/out/python"
      cp -R "$contact_art"/. "$contact_cw/out/python/"
      cp "$contact_source" "$contact_cw/host.py"
      printf '{ "typeCheckingMode": "strict", "pythonVersion": "3.10", "extraPaths": ["out/python/src"] }\n' > "$contact_cw/pyrightconfig.json"
      ( cd "$contact_cw" && $PYRIGHT host.py ) > "$contact_cw/log" 2>&1 || return 1
      ( cd "$contact_cw" && PYTHONPATH=out/python/src python3 -B host.py ) > "$contact_cw/stdout" 2> "$contact_cw/log" || return 1 ;;
    rust)
      run_compiler rustc "$contact_art/src/lib.rs" --crate-type=rlib --crate-name=contacts --edition=2024 -C debuginfo=0 --out-dir "$contact_cw" > "$contact_cw/log" 2>&1 || return 1
      run_compiler rustc "$contact_source" --extern "contacts=$contact_cw/libcontacts.rlib" --edition=2024 -C debuginfo=0 -o "$contact_cw/host" >> "$contact_cw/log" 2>&1 || return 1
      "$contact_cw/host" > "$contact_cw/stdout" 2>> "$contact_cw/log" || return 1 ;;
    java)
      mkdir -p "$contact_cw/classes"
      cp "$contact_source" "$contact_cw/Host.java"
      run_compiler javac -d "$contact_cw/classes" "$contact_art"/contacts/*.java "$contact_cw/Host.java" > "$contact_cw/log" 2>&1 || return 1
      java -cp "$contact_cw/classes" Host > "$contact_cw/stdout" 2>> "$contact_cw/log" || return 1 ;;
    go)
      mkdir -p "$contact_cw/package" "$contact_cw/host"
      cp "$contact_art"/*.go "$contact_art/go.mod" "$contact_cw/package/"
      cp "$contact_source" "$contact_cw/host/main.go"
      cat > "$contact_cw/host/go.mod" <<'CONTACT_GO'
module contacts-host

go 1.27

require kio/pkg-contacts v0.0.0

replace kio/pkg-contacts => ../package
CONTACT_GO
      ( cd "$contact_cw/host" && GOWORK=off GOPROXY=off GOTOOLCHAIN=local run_compiler go build -o "$contact_cw/client" . ) > "$contact_cw/log" 2>&1 || return 1
      "$contact_cw/client" > "$contact_cw/stdout" 2>> "$contact_cw/log" || return 1 ;;
    swift)
      mkdir -p "$contact_cw/Deps/contacts" "$contact_cw/Sources/ContactClient"
      cp -R "$contact_art"/. "$contact_cw/Deps/contacts/"
      cp "$contact_source" "$contact_cw/Sources/ContactClient/main.swift"
      cat > "$contact_cw/Package.swift" <<'CONTACT_SWIFT'
// swift-tools-version: 6.3
import PackageDescription

let package = Package(
    name: "ContactClient",
    dependencies: [.package(path: "Deps/contacts")],
    targets: [
        .executableTarget(
            name: "ContactClient",
            dependencies: [.product(name: "Contacts", package: "contacts")]
        )
    ]
)
CONTACT_SWIFT
      ( cd "$contact_cw" && run_compiler swift run --scratch-path "$contact_cw/build" ContactClient ) > "$contact_cw/stdout" 2> "$contact_cw/log" || return 1 ;;
    haskell)
      mkdir -p "$contact_cw/project/out/haskell" "$contact_cw/project/host"
      cp -R "$contact_art"/. "$contact_cw/project/out/haskell/"
      cp "$contact_source" "$contact_cw/project/host/Main.hs"
      printf 'packages: out/haskell host\nactive-repositories: :none\n' > "$contact_cw/project/cabal.project"
      cat > "$contact_cw/project/host/host.cabal" <<'CONTACT_CABAL'
cabal-version: 2.4
name: contacts-example-host
version: 0.0.0
build-type: Simple
executable contacts-example-host
  main-is: Main.hs
  build-depends: base, kio-contacts
  default-language: Haskell2010
CONTACT_CABAL
      ( cd "$contact_cw/project" && run_compiler cabal v2-build --offline exe:contacts-example-host ) > "$contact_cw/log" 2>&1 || return 1
      contact_binary=$(cd "$contact_cw/project" && cabal list-bin --offline exe:contacts-example-host 2>> "$contact_cw/log") || return 1
      "$contact_binary" > "$contact_cw/stdout" 2>> "$contact_cw/log" || return 1 ;;
    *) return 1 ;;
  esac
}

compile_page() {
  page=$1; hraw=$2; nf=$3; art=$4; cw=$5
  case "$page" in
    rust) compile_rust "$hraw" "$nf" "$art" "$cw" ;;
    go) compile_go "$hraw" "$nf" "$art" "$cw" ;;
    java) compile_java "$hraw" "$nf" "$art" "$cw" ;;
    swift) compile_swift "$hraw" "$nf" "$art" "$cw" ;;
    haskell) compile_haskell "$hraw" "$nf" "$art" "$cw" ;;
    ts) compile_ts "$hraw" "$nf" "$art" "$cw" ;;
    js) compile_js "$hraw" "$nf" "$art" "$cw" ;;
    python) compile_python "$hraw" "$nf" "$art" "$cw" ;;
  esac
}

# ---------------------------------------------------------------------------
# Main per-page loop.
# ---------------------------------------------------------------------------
fail=0; skipped=0; SUMMARY=""
for page in $PAGES; do
  printf '\n========== host-docs-snippets: %s ==========\n' "$page"
  pagemd="$REPO_ROOT/docs/hosts/$page.md"
  [ -f "$pagemd" ] || { printf 'FAIL %s: no docs/hosts/%s.md\n' "$page" "$page" >&2; fail=1; continue; }

  pw="$WORK/$page"; mkdir -p "$pw"
  raw="$pw/raw"; mkdir -p "$raw"
  pkg="$pw/pkg"; mkdir -p "$pkg"

  # 1. Materialize the example package from the page's kio fences.
  if ! awk -v raw="$raw" -f "$EXTRACT_AWK" "$pagemd" >"$pw/manifest" 2>"$pw/extract.err"; then
    printf 'FAIL %s: fence extraction error:\n' "$page" >&2; sed 's/^/  /' "$pw/extract.err" >&2; fail=1; continue
  fi
  if [ ! -s "$pw/manifest" ]; then
    printf 'FAIL %s: no buildable kio fences (page does not assemble into a package)\n' "$page" >&2; fail=1; continue
  fi
  while IFS="$(printf '\t')" read -r rawf path; do
    mkdir -p "$pkg/$(dirname "$path")"; cp "$raw/$rawf" "$pkg/$path"
  done < "$pw/manifest"
  printf '  materialized: %s\n' "$(cd "$pkg" && find . -name '*.kio' | sort | tr '\n' ' ')"

  # 2. Build the package for this target.
  if ! ( cd "$pkg" && run_compiler "$KIO" build "$page" ) >"$pw/build.log" 2>&1; then
    printf 'FAIL %s: kio build %s failed:\n' "$page" "$page" >&2; sed 's/^/  /' "$pw/build.log" >&2; fail=1; continue
  fi
  artifact="$pkg/out/$page"
  printf '  built: out/%s\n' "$page"

  # 3. Extract host-language fences.
  hraw="$pw/host"; contacts_raw="$pw/contacts-host"; mkdir -p "$hraw" "$contacts_raw"
  if ! awk -v raw="$hraw" -v contacts="$contacts_raw" -v tag="$page" -f "$HOSTFENCES_AWK" "$pagemd" >"$pw/hostlist"; then
    printf 'FAIL %s: invalid host fence\n' "$page" >&2; fail=1; continue
  fi
  nfences=$(awk 'END {print NR}' "$pw/hostlist")
  if [ "$nfences" = 0 ]; then
    printf 'FAIL %s: no %s host-language fences on the page\n' "$page" "$page" >&2; fail=1; continue
  fi

  if [ ! -f "$contacts_raw/host_1" ] || [ -f "$contacts_raw/host_2" ]; then
    printf 'FAIL %s: contacts example requires one host fence\n' "$page" >&2
    fail=1
    continue
  fi
  contact_pkg="$pw/contacts-pkg"; mkdir -p "$contact_pkg"
  # The visible Kio source is exactly the source used to generate the facade.
  if ! awk '
    /^<!-- contacts-source -->$/ { if (seen++) exit 2; next_fence = 1; next }
    next_fence && /^```kio[[:space:]]+\{variant=module\}[[:space:]]*$/ { in_source = 1; next_fence = 0; next }
    in_source && /^```[[:space:]]*$/ { in_source = 0; complete++; next }
    in_source { print }
    END { if (seen != 1 || complete != 1 || in_source) exit 1 }
  ' "$pagemd" > "$contact_pkg/contacts.kio" ||
     ! cmp -s "$REPO_ROOT/ci/fixtures/host-docs/contacts.kio" "$contact_pkg/contacts.kio"; then
    printf 'FAIL %s: contacts source fence must match the shared example\n' "$page" >&2
    fail=1
    continue
  fi

  tool=$(lang_tool "$page")
  if [ -z "$tool" ] || ! command -v "${tool%% *}" >/dev/null 2>&1; then
    if required_page "$page"; then
      printf 'FAIL %s: required host toolchain became unavailable\n' "$page" >&2; fail=1; continue
    fi
    printf '  SKIP host-fence compile: toolchain %s not installed (%s fences)\n' "${tool:-<none>}" "$nfences"
    skipped=$((skipped + 1))
    SUMMARY="$SUMMARY\n  $page: built ok, host-fence compile SKIPPED ($nfences fences, no ${tool:-toolchain})"
    continue
  fi

  cw="$pw/compile"; mkdir -p "$cw"
  if compile_page "$page" "$hraw" "$nfences" "$artifact" "$cw"; then
    validated=$(cat "$cw/validated" 2>/dev/null || printf '0')
    printf '  validated %s/%s host fence(s)\n' "$validated" "$nfences"
    if [ "$validated" = 0 ]; then
      printf 'FAIL %s: zero validated host fences (no-silent-skip)\n' "$page" >&2; fail=1
    fi
    case "$page" in
      js) level='syntax checked; worked host executed with output and Unit-result assertions' ;;
      python) level='syntax checked; typed facade imports strict checked; typed host executed with output assertion; dynamic host executed with output assertion; callback host executed against its generated stage' ;;
      haskell) level='Cabal host compiled against exposed modules; worked host executed with output and Box assertions' ;;
      *) level='compiled/type checked (including documented self-contained illustrations)' ;;
    esac
    SUMMARY="$SUMMARY\n  $page: $validated/$nfences host fences $level"
  else
    fail=1
    SUMMARY="$SUMMARY\n  $page: HOST FENCE VALIDATION FAILED"
  fi

  case "$page" in
    ts) contact_baseline=v5_0 ;; js) contact_baseline=es2020 ;;
    python) contact_baseline=v3_10 ;; rust) contact_baseline=v1_85 ;;
    java) contact_baseline=v21 ;; haskell) contact_baseline=ghc9_10 ;;
    go) contact_baseline=v1_27 ;; swift) contact_baseline=v6_3 ;;
  esac
  cat > "$contact_pkg/contacts.pkg.kio" <<CONTACTS
pkg contacts;
build {
target $page { out "out/$page/"; baseline $contact_baseline }
}
bridge { contacts }
CONTACTS
  if ! ( cd "$contact_pkg" && run_compiler "$KIO" build "$page" ) > "$pw/contacts-build.log" 2>&1; then
    printf 'FAIL %s: contacts package build failed:\n' "$page" >&2
    sed 's/^/  /' "$pw/contacts-build.log" >&2
    fail=1
    continue
  fi
  contacts_cw="$pw/contacts-compile"; mkdir -p "$contacts_cw"
  contacts_ok=0
  if [ "$page" = ts ]; then
    compile_contacts_ts "$contacts_raw/host_1" "$contact_pkg/out/$page" "$contacts_cw" && contacts_ok=1
  else
    compile_contacts_native "$page" "$contacts_raw/host_1" "$contact_pkg/out/$page" "$contacts_cw" && contacts_ok=1
  fi
  printf '%s\n' 'Ada <ada@example.test>' 'Contact not found' > "$contacts_cw/expected"
  if [ "$contacts_ok" = 1 ] && ! diff -u "$contacts_cw/expected" "$contacts_cw/stdout"; then
    printf 'FAIL %s: contacts example printed unexpected output\n' "$page" >&2
    contacts_ok=0
  fi
  if [ "$contacts_ok" = 1 ]; then
    SUMMARY="$SUMMARY\n  $page contacts: host checked and executed against generated package"
  else
    [ ! -f "$contacts_cw/log" ] || report_fail "$page" "$contacts_raw/host_1" "$contacts_cw/log"
    fail=1
    SUMMARY="$SUMMARY\n  $page contacts: HOST VALIDATION FAILED"
  fi
done

printf '\n========== host-docs-snippets: summary =========='
printf '%b\n' "$SUMMARY"
[ "$skipped" != 0 ] && printf '(%s page(s) had their host-fence compile skipped for an absent toolchain)\n' "$skipped"

if [ "$fail" != 0 ]; then printf '\nhost-docs-snippets: FAILED\n' >&2; exit 1; fi
printf '\nhost-docs-snippets: PASSED\n'
