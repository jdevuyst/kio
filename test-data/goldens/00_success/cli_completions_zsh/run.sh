#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

script=$("$KIO_BIN" completions zsh) || fail "kio completions zsh: non-zero exit"
[ -n "$script" ] || fail "kio completions zsh: empty stdout"

printf '%s\n' "$script" | head -n1 | grep -q '^#compdef kio$' \
  || fail "kio completions zsh: missing '#compdef kio' autoload header on line 1"

"$KIO_BIN" --help | sed -n '/^Subcommands:/,/^Options:/p' \
  | grep -oE '^  [a-z][a-z-]*' | tr -d ' ' | while IFS= read -r cmd; do
  [ -n "$cmd" ] || continue
  printf '%s\n' "$script" | grep -q "$cmd" \
    || fail "kio completions zsh: script does not complete subcommand '$cmd'"
done

if command -v zsh >/dev/null 2>&1; then
  printf '%s\n' "$script" > _kio
  zsh -n _kio || fail "kio completions zsh: generated script has a zsh syntax error"
  rm -f _kio
fi
