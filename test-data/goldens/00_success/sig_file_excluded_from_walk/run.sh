#!/bin/sh
# A package shipping a `<name>.sig.kio` signature changelog alongside
# its modules must `check` / `build` / `fmt` / `doc` cleanly: the sig
# file shares the `.kio` extension. Module discovery excludes the
# changelog, and the formatter routes it to the signature parser.
set -u
cd workdir || exit

"$KIO_BIN" check || exit
"$KIO_BIN" build "$KIO_TARGET" || exit
# On Haskell, GHC-compile the emitted module under `compile-only` so the
# build is type-checked, not merely emitted.
if [ "$KIO_TARGET" = haskell ]; then
  "$KIO_RUNNER" --protocol compile-only "out/$KIO_TARGET" || exit
fi
"$KIO_BIN" fmt --check || exit
"$KIO_BIN" doc check || exit

# Formatting this canonical signature by its explicit path preserves its bytes.
cp app.sig.kio app.sig.kio.before || exit
"$KIO_BIN" fmt app.sig.kio || exit
cmp app.sig.kio.before app.sig.kio || exit
rm -f app.sig.kio.before
