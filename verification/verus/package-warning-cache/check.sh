#!/bin/sh
set -eu
: "${VERUS:?set VERUS to the pinned verifier executable}"
: "${TMPDIR:?set TMPDIR to a writable temporary directory}"
subject=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
python3 "$subject/check.py" "$VERUS"
if [ -n "${KIO:-}${KIO_PRIME:-}" ]; then
  python3 "$subject/native.py" "${KIO:?set KIO to the full compiler}" "${KIO_PRIME:?set KIO_PRIME to the standalone compiler}"
fi
