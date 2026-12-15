#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

script=$("$KIO_BIN" completions bash) || fail "kio completions bash: non-zero exit"
[ -n "$script" ] || fail "kio completions bash: empty stdout"

printf '%s\n' "$script" | grep -q 'complete -F _kio kio' \
  || fail "kio completions bash: missing 'complete -F _kio kio' registration"

# Every subcommand the bare `kio` usage names must be completable.
# Derive the set from `kio --help` so the assertion tracks the
# binary's actual surface (the feature-gated `lsp` / `repl` lines
# appear only when compiled in).
"$KIO_BIN" --help | sed -n '/^Subcommands:/,/^Options:/p' \
  | grep -oE '^  [a-z][a-z-]*' | tr -d ' ' | while IFS= read -r cmd; do
  [ -n "$cmd" ] || continue
  printf '%s\n' "$script" | grep -q "$cmd" \
    || fail "kio completions bash: script does not complete subcommand '$cmd'"
done

# Syntax-check with bash when available; skip cleanly otherwise.
if command -v bash >/dev/null 2>&1; then
  printf '%s\n' "$script" > comp.bash
  bash -n comp.bash || fail "kio completions bash: generated script has a bash syntax error"
  rm -f comp.bash
fi
