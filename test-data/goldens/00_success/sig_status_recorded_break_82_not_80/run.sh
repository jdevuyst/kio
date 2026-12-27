#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || { printf 'cannot make scratch dir\n' >&2; exit 1; }
cp -R workdir/app.pkg.kio workdir/src "$scratch/" || exit 1
cd "$scratch" || exit 1

expect_exit() {
  want=$1
  shift
  "$@" >/dev/null 2>&1
  got=$?
  if [ "$got" -ne "$want" ]; then
    # shellcheck disable=SC2016
    printf 'expected exit %s from `%s`, got %s\n' "$want" "$*" "$got" >&2
    exit 1
  fi
}

# Record the fresh surface and seal v(1) -> open v(2).
expect_exit 0 "$KIO_BIN" sig stage --force
expect_exit 0 "$KIO_BIN" sig commit
expect_exit 0 "$KIO_BIN" sig status

# Break: remove `alpha` (api) AND `gamma` (core) — two sibling sections.
printf 'mod api;\n\npub fn beta() -> . { () }\n' > src/api.kio
printf 'mod core;\n\npub fn delta() -> . { () }\n' > src/core.kio

# Hand-write a recorded break draft in NON-CANONICAL order: the v(2)
# remove block lists `core` before `api`. A semantic (order-insensitive)
# recorded-equality check reads this as recorded -> 82.
cat > app.sig.kio <<'SIG'
sig app v(2);

v(1) {
  nonbreaking {
    add {
      mod api {
        pub fn alpha() -> .;
        pub fn beta() -> .;
      };
      mod core {
        pub fn delta() -> .;
        pub fn gamma() -> .;
      }
    }
  }
}

v(2) {
  breaking {
    remove {
      core.gamma;
      api.alpha
    }
  }
}
SIG

# The reordered recorded break must read 82, not 80.
expect_exit 82 "$KIO_BIN" sig status
# And `commit` must accept the reordered-but-equivalent recorded draft.
expect_exit 0 "$KIO_BIN" sig commit
expect_exit 0 "$KIO_BIN" sig status

# Case (2): seal a fresh baseline, force-record a break, then append a
# compatible export WITHOUT recording it. The recorded break outranks the
# unrecorded compatible drift -> 82, not 80.
rm -f app.sig.kio
printf 'mod api;\n\npub fn alpha() -> . { () }\n\npub fn beta() -> . { () }\n' > src/api.kio
printf 'mod core;\n\npub fn gamma() -> . { () }\n\npub fn delta() -> . { () }\n' > src/core.kio
expect_exit 0 "$KIO_BIN" sig stage --force
expect_exit 0 "$KIO_BIN" sig commit
# Break: drop `alpha`; force-record it.
printf 'mod api;\n\npub fn beta() -> . { () }\n' > src/api.kio
expect_exit 0 "$KIO_BIN" sig stage --force
expect_exit 82 "$KIO_BIN" sig status
# Now ALSO add a compatible export, unrecorded.
printf 'mod api;\n\npub fn beta() -> . { () }\n\npub fn extra() -> . { () }\n' > src/api.kio
expect_exit 82 "$KIO_BIN" sig status
