#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

script=$("$KIO_BIN" completions fish) || fail "kio completions fish: non-zero exit"
[ -n "$script" ] || fail "kio completions fish: empty stdout"

printf '%s\n' "$script" | grep -q '^complete -c kio' \
  || fail "kio completions fish: missing completion registration"

if command -v fish >/dev/null 2>&1; then
  printf '%s\n' "$script" > kio.fish
  fish --no-config --no-execute kio.fish || fail "kio completions fish: syntax error"
  offered=$(fish --no-config -c 'source ./kio.fish; and complete -C "kio "') \
    || fail "kio completions fish: could not complete the first word"
  rm -f kio.fish
else
  offered=$(printf '%s\n' "$script" | sed -n "s/^complete -c kio -n '__kio_command_is --' -a '\\([^']*\\)'$/\\1/p")
fi

commands=$("$KIO_BIN" --help | sed -n '/^Subcommands:/,/^Options:/p' \
  | grep -oE '^  [a-z][a-z-]*' | tr -d ' ')
[ -n "$commands" ] || fail "no subcommands found in kio --help"
for cmd in $commands; do
  printf '%s\n' "$offered" | grep -Fxq "$cmd" \
    || fail "kio completions fish: missing subcommand '$cmd'"
done
