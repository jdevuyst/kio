#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

script=$("$KIO_BIN" completions fish) || fail "kio completions fish: non-zero exit"
[ -n "$script" ] || fail "kio completions fish: empty stdout"

printf '%s\n' "$script" | grep -q '^complete -c kio' \
  || fail "kio completions fish: missing 'complete -c kio' directive"

"$KIO_BIN" --help | sed -n '/^Subcommands:/,/^Options:/p' \
  | grep -oE '^  [a-z][a-z-]*' | tr -d ' ' | while IFS= read -r cmd; do
  [ -n "$cmd" ] || continue
  printf '%s\n' "$script" \
    | grep -q "__fish_use_subcommand' -a '$cmd'" \
    || fail "kio completions fish: script does not offer subcommand '$cmd'"
done

if command -v fish >/dev/null 2>&1; then
  printf '%s\n' "$script" > kio.fish
  fish --no-execute kio.fish \
    || fail "kio completions fish: generated script has a fish syntax error"
  rm -f kio.fish
fi
