#!/bin/sh
#
# Reference token snapshots and cross-tokenizer agreement.
#
# Verifies — over the curated fixtures under
# `test-data/highlight-corpus/` — that the three Kio tokenizers agree:
#
#   1. `kio debug tokens` (the reference; `kio-rs/src/tokens.rs`)
#   2. tree-sitter, via `tools/tree-sitter-kio/grammar.js` and
#      an in-process WASM parser
#   3. TextMate, via `tools/textmate-kio/kio.tmLanguage.json` loaded
#      through the `vscode-textmate` engine (same engine VS Code
#      uses internally)
#
# Tree-sitter must match (1) after coalescing adjacent equal documentation roles;
# its explicit line-local literal fallback remains neutral. A named malformed
# wrapper fixture compares containment/resumption, not identical recovery colors
# inside authenticated embedded payload. Two named malformed source fixtures
# compare lexical kinds/spans; call-stage recovery resumes exact roles at its
# following declaration. Normal example contexts remain exact.
# TextMate may remain neutral only when later-line evidence disambiguates a
# role: its line-oriented engine cannot revise earlier lines from that evidence.
# Every positive TextMate classification must agree; the focused raw-scope
# fixtures also pin provable roles and paired ambiguous prefixes.
# Embedded examples use the ordinary Kio grammar per physical line; its lexical
# recovery may color the full parser's raw-code floor without claiming a parsed
# role. No such exception crosses a documentation fence or payload boundary.
#
# Implementation: a Node.js driver at `ci/infra/highlight-agreement-js/`
# checks each canonical compiler dump against the stored bytes and both editor tokenizers. The script
# itself just builds the kio binary, regenerates the tree-sitter
# parser, builds the parser WASM, installs Node deps, and invokes
# the driver. CI gains
# Node and `tree-sitter-cli` as toolchain dependencies; both are
# already required for the wider syntax-highlighting track.
#
# POSIX sh only.

set -eu

if [ $# -gt 0 ]; then
  case "$1" in
    -h|--help)
      cat <<'EOF'
Usage: sh ci/checks/orchestrators/highlight-agreement.sh

Checks exact compiler token snapshots and cross-tokenizer agreement
(kio debug tokens / tree-sitter / TextMate) over test-data/highlight-corpus/. See the header comment for
the full contract.
EOF
      exit 0
      ;;
    *) printf 'unknown option: %s\n' "$1" >&2; exit 2 ;;
  esac
fi

SCRIPT_DIR=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
REPO_ROOT=$(CDPATH='' cd -- "$SCRIPT_DIR/../../.." && pwd)
# shellcheck disable=SC1091
. "$SCRIPT_DIR/lib/common.sh"
CORPUS_DIR="$REPO_ROOT/test-data/highlight-corpus"
TS_GRAMMAR_DIR="$REPO_ROOT/tools/tree-sitter-kio"
TM_GRAMMAR_PATH="$REPO_ROOT/tools/textmate-kio/kio.tmLanguage.json"
AGREEMENT_DIR="$REPO_ROOT/ci/infra/highlight-agreement-js"

if ! command -v tree-sitter >/dev/null 2>&1; then
  # shellcheck disable=SC2016 # backticks are literal text
  printf 'highlight-agreement: `tree-sitter` CLI not found on PATH.\n' >&2
  # shellcheck disable=SC2016
  printf '  install: `mise install --locked tree-sitter`\n' >&2
  exit 2
fi

if ! command -v node >/dev/null 2>&1; then
  # shellcheck disable=SC2016
  printf 'highlight-agreement: `node` not found on PATH.\n' >&2
  exit 2
fi

# Shared Kiodoc decisions and their target projections are checked before any
# parser build; a stale generated leaf must not pass merely by being compiled.
node "$REPO_ROOT/tools/kiodoc-grammar/generate.mjs" --check
node "$REPO_ROOT/tools/textmate-kio/doc-rule.mjs" --check

init_orchestrator_tmp highlight-agreement
# shellcheck disable=SC2317 # Invoked by the EXIT trap below.
cleanup_highlight_agreement() {
  cleanup_status=$?
  trap '' HUP INT TERM
  trap - EXIT
  rm -rf "$ORCHESTRATOR_TMP"
  exit "$cleanup_status"
}
trap cleanup_highlight_agreement EXIT
trap 'exit 130' INT
trap 'exit 143' TERM
trap 'exit 129' HUP
# Regenerate from the grammar and its external scanner, then verify the files
# compiled by consumers before building the WASM used by the agreement check.
parser_dir="$ORCHESTRATOR_TMP/tree-sitter-kio"
TS_WASM_PATH="$ORCHESTRATOR_TMP/tree-sitter-kio.wasm"
mkdir -p "$parser_dir/src"
cp "$TS_GRAMMAR_DIR/grammar.js" "$TS_GRAMMAR_DIR/tree-sitter.json" \
  "$TS_GRAMMAR_DIR/package.json" "$parser_dir/"
cp -R "$TS_GRAMMAR_DIR/queries" "$parser_dir/queries"
cp "$TS_GRAMMAR_DIR/src/scanner.c" "$TS_GRAMMAR_DIR/src/doc_rules.h" "$parser_dir/src/"
( cd "$parser_dir" && tree-sitter generate )
for generated in grammar.json node-types.json parser.c \
  tree_sitter/alloc.h tree_sitter/array.h tree_sitter/parser.h; do
  if ! cmp -s "$TS_GRAMMAR_DIR/src/$generated" "$parser_dir/src/$generated"; then
    printf 'highlight-agreement: regenerate tools/tree-sitter-kio/src/%s\n' "$generated" >&2
    exit 1
  fi
done

KIO_BIN="$ORCHESTRATOR_TMP/kio"
build_corpus_tool_binary \
  kio-lsp-cli "$REPO_ROOT/kio-rs" kio "$KIO_BIN" --all-features --bins
( cd "$parser_dir" && tree-sitter build --wasm -o "$TS_WASM_PATH" )

# Install / refresh Node dependencies for the driver. `npm ci` if
# `package-lock.json` is present (deterministic), else `npm install`.
if [ -f "$AGREEMENT_DIR/package-lock.json" ]; then
  ( cd "$AGREEMENT_DIR" && npm ci --no-fund --no-audit --silent )
else
  ( cd "$AGREEMENT_DIR" && npm install --no-fund --no-audit --silent )
fi

# Run the driver. It walks the corpus and reports fixture failures
# plus a summary; non-zero exit on any failure.
node "$AGREEMENT_DIR/check.mjs" \
  "$CORPUS_DIR" \
  "$TS_WASM_PATH" \
  "$TM_GRAMMAR_PATH" \
  "$KIO_BIN"
