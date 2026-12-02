#!/bin/sh
# Exercise the compiler proxy's custom golden equiv-discharge observation.
set -eu

script_dir=$(CDPATH='' cd -- "$(dirname -- "$0")" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT HUP INT TERM
mkdir -p "$scratch/proxy/bin" "$scratch/proxy/real" "$scratch/workdir" \
  "$scratch/copy" "$scratch/unrelated" "$scratch/equiv" "$scratch/warnings"
cp "$script_dir/../../infra/kio-compiler-proxy.sh" "$scratch/proxy/bin/kio"
chmod +x "$scratch/proxy/bin/kio"

cat >"$scratch/admission" <<'STUB'
#!/bin/sh
shift 3
exec "$@"
STUB
cat >"$scratch/compiler" <<'STUB'
#!/bin/sh
printf '%s\n' "$*"
case "$*" in 'test failing.kio') exit 50 ;; esac
STUB
chmod +x "$scratch/compiler"
printf '%s\n' "$scratch/admission" >"$scratch/proxy/admission-path"
printf '%s\n' "$scratch/compiler" >"$scratch/proxy/real/kio.path"
printf '%s\n' 'equiv sample { () == () }' >"$scratch/workdir/law.kio"
cp "$scratch/workdir/law.kio" "$scratch/copy/law.kio"
printf '%s\n' "$scratch/workdir/law.kio" >"$scratch/sources"

export KIO_TEST_EQUIV_SCOPE="$scratch/equiv"
export KIO_TEST_WARNING_DIR="$scratch/warnings"
export KIO_TEST_WARNING_CASE="$scratch"
kio="$scratch/proxy/bin/kio"
marker="$scratch/equiv/discharged"

expect() (
  directory=$1
  expected_status=$2
  expected_marker=$3
  shift 3
  rm -f "$marker"
  printf '%s\n' "$scratch/workdir" "$scratch/sources" "$expected_status" \
    >"$scratch/equiv/inputs"
  cd "$scratch/$directory"
  actual_status=0
  "$@" >"$scratch/stdout" || actual_status=$?
  actual_marker=no
  [ ! -f "$marker" ] || actual_marker=yes
  if [ "$actual_marker" != "$expected_marker" ]; then
    printf 'equiv-discharge: %s in %s exited %s, expected evidence %s, got %s\n' \
      "$*" "$directory" "$actual_status" "$expected_marker" "$actual_marker" >&2
    exit 1
  fi
)

expect workdir 0 yes "$kio" --no-cache test law.kio
grep -Fxq -- '--no-cache test law.kio' "$scratch/stdout"
expect workdir 0 no echo kio test
expect unrelated 0 no "$kio" test
expect workdir 0 no "$kio" test --help
expect copy 0 yes "$kio" test
expect workdir 50 yes "$kio" test failing.kio
expect workdir 50 no "$kio" test
expect workdir 0 no "$kio" test failing.kio
printf 'equiv-discharge: proxy controls passed\n'
