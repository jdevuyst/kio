#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/private-member-guidance.XXXXXX") || exit 1

cd workdir || exit 1
"$KIO_BIN" check >"$scratch/stdout" 2>"$scratch/stderr"
status=$?

cat "$scratch/stdout"
cat "$scratch/stderr" >&2

if [ "$status" -ne 14 ]; then
  printf 'private_newtype_member_guidance: expected exit 14, got %s\n' "$status" >&2
  exit 1
fi
if grep -Fq 'get' "$scratch/stderr"; then
  # shellcheck disable=SC2016 # backticks are literal diagnostic text
  printf 'private_newtype_member_guidance: diagnostic exposed private member `get`\n' >&2
  exit 1
fi
if ! grep -Fq 'mk' "$scratch/stderr"; then
  # shellcheck disable=SC2016 # backticks are literal diagnostic text
  printf 'private_newtype_member_guidance: diagnostic omitted accessible member `mk`\n' >&2
  exit 1
fi

exit 14
