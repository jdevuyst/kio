#!/bin/sh
set -u

fail() {
  printf '%s\n' "$1" >&2
  exit 1
}

script=$("$KIO_BIN" completions bash) || fail "kio completions bash: non-zero exit"
[ -n "$script" ] || fail "kio completions bash: empty stdout"

printf '%s\n' "$script" | grep -Eq '^complete( -o [a-z]+)* -F _kio kio$' \
  || fail "kio completions bash: missing completion registration"

if command -v bash >/dev/null 2>&1; then
  printf '%s\n' "$script" > comp.bash
  bash -n comp.bash || fail "kio completions bash: syntax error"
  offered=$(bash --noprofile --norc -c '
    . ./comp.bash || exit 1
    COMP_WORDS=(kio "")
    COMP_CWORD=1
    _kio || exit 1
    printf "%s\n" "${COMPREPLY[@]}"
  ') || fail "kio completions bash: could not complete the first word"
  rm -f comp.bash
else
  offered=$(printf '%s\n' "$script" | sed -n 's/^ *local subcommands="\([^"]*\)"$/\1/p' | tr ' ' '\n')
fi

commands=$("$KIO_BIN" --help | sed -n '/^Subcommands:/,/^Options:/p' \
  | grep -oE '^  [a-z][a-z-]*' | tr -d ' ')
[ -n "$commands" ] || fail "no subcommands found in kio --help"
for cmd in $commands; do
  printf '%s\n' "$offered" | grep -Fxq "$cmd" \
    || fail "kio completions bash: missing subcommand '$cmd'"
done
