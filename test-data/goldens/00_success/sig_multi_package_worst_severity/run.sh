#!/bin/sh
set -u

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || { printf 'cannot make scratch dir\n' >&2; exit 1; }
cp -R workdir/pkg_a workdir/pkg_b "$scratch/" || exit 1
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

# Sealed baseline both packages share: v(1) records `api.serve`, header
# at v(2). The open v(2) draft (when present) records the break.
sealed_v1='sig %s v(2);

v(1) {
  nonbreaking {
    add {
      mod api {
        pub fn serve() -> .;
      }
    }
  }
}
'
recorded_break='sig %s v(2);

v(1) {
  nonbreaking {
    add {
      mod api {
        pub fn serve() -> .;
      }
    }
  }
}

v(2) {
  breaking {
    remove {

        api.serve;

    }
  };
  nonbreaking {
    add {
      mod api {
        pub fn other() -> .;
      }
    }
  }
}
'

# === Pairing 1: A = 82, B = 81 -> overall 82 ===
# A: live dropped `serve` (exports `other`); the open v(2) draft records
# the break -> 82.
printf 'mod api;\n\npub fn other() -> . { () }\n' > pkg_a/src/api.kio
# shellcheck disable=SC2059
printf "$recorded_break" alpha > pkg_a/alpha.sig.kio
# B: fresh package (one export, no sig) -> 81.
printf 'mod api;\n\npub fn serve() -> . { () }\n' > pkg_b/src/api.kio
rm -f pkg_b/beta.sig.kio
expect_exit 82 "$KIO_BIN" sig status

# === Pairing 2: A = 80, B = 82 -> overall 80 ===
# A: live dropped `serve`, but only the sealed v(1) is recorded (no v(2)
# draft) -> the break is unrecorded -> 80.
printf 'mod api;\n\npub fn other() -> . { () }\n' > pkg_a/src/api.kio
# shellcheck disable=SC2059
printf "$sealed_v1" alpha > pkg_a/alpha.sig.kio
# B: recorded unsealed break -> 82.
printf 'mod api;\n\npub fn other() -> . { () }\n' > pkg_b/src/api.kio
# shellcheck disable=SC2059
printf "$recorded_break" beta > pkg_b/beta.sig.kio
expect_exit 80 "$KIO_BIN" sig status
