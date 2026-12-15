#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || { printf 'cannot make scratch dir\n' >&2; exit 1; }
cp workdir/app.pkg.kio workdir/api.kio "$scratch/" || exit 1
cd "$scratch" || exit 1

# Record the compatible export addition into the draft, then seal it
# with a changelog message.
"$KIO_BIN" sig stage >/dev/null 2>&1 || {
  # shellcheck disable=SC2016
  printf '`kio sig stage` should succeed on the fresh export add\n' >&2
  exit 1
}
"$KIO_BIN" sig commit -m "drop legacy auth" >/dev/null 2>&1 || {
  # shellcheck disable=SC2016
  printf '`kio sig commit -m` should seal v(1)\n' >&2
  exit 1
}

# The sealed v(1) block carries the message as a `///` doc-comment.
grep -q '^/// drop legacy auth$' app.sig.kio || {
  # shellcheck disable=SC2016
  printf 'sealed block should carry `/// drop legacy auth`; file:\n' >&2
  cat app.sig.kio >&2
  exit 1
}

# `kio sig log` displays the message.
"$KIO_BIN" sig log | grep -q 'drop legacy auth' || {
  # shellcheck disable=SC2016
  printf '`kio sig log` should show the changelog message\n' >&2
  exit 1
}

# The changelog round-trips: a follow-up `kio sig stage` re-parses and
# re-emits the file (the open v(2) draft is empty, so nothing changes),
# leaving it byte-identical — parse -> emit is stable with the
# version-block doc present.
cp app.sig.kio app.sig.kio.before
"$KIO_BIN" sig stage >/dev/null 2>&1 || exit 1
if ! cmp -s app.sig.kio app.sig.kio.before; then
  printf 'changelog should round-trip byte-identically; diff:\n' >&2
  diff app.sig.kio.before app.sig.kio >&2
  exit 1
fi
