#!/bin/sh
# SUBJECT: Case-folded Haskell directory allocation preserves source and historical priority.
# CONTRACT: specs/backends/haskell.md, Native module conflicts.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.haskell-portable-directories.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
CABAL_DIR="$scratch/cabal"
export CABAL_DIR
unset CABAL_CONFIG
mkdir -p "$CABAL_DIR"
printf 'active-repositories: :none\n' > "$CABAL_DIR/config"

cp -R workdir "$scratch/workdir"
cp -R workdir "$scratch/generated-first"
cp -R workdir "$scratch/source-first"
cp source-first/app.sig.kio "$scratch/source-first/app.sig.kio"
cd "$scratch/workdir"
rm app.sig.kio

check_tree() {
  find "$1" -type d -print > "$scratch/paths"
  LC_ALL=C tr '[:upper:]' '[:lower:]' < "$scratch/paths" > "$scratch/folded"
  LC_ALL=C sort "$scratch/folded" > "$scratch/sorted"
  uniq -d "$scratch/sorted" > "$scratch/collisions"
  if [ -s "$scratch/collisions" ]; then
    cat "$scratch/collisions" >&2
    exit 1
  fi
}

check_file() {
  if ! grep -Fxq "./$1" "$scratch/files"; then
    printf 'Missing Haskell module file: %s\n' "$1" >&2
    exit 1
  fi
}

check_package() (
  cd "$scratch/$1"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  cd out/haskell
  find . -type f -print > "$scratch/files"
  # Directory allocation preserves the exact published whole-file leaves.
  check_file "App/Types/Api/$2.hs"
  check_file "App/Types/Api/$3.hs"
  check_tree .
  prefix=App/Interface/Views/Members/Api
  check_file "$prefix/$2/Get.hs"
  check_file "$prefix/$2/Mk.hs"
  check_file "$prefix/$3/Other.hs"
  cabal sdist --list-only > "$scratch/sdist.log" 2>&1 ||
    { cat "$scratch/sdist.log" >&2; exit 1; }
)

check_native() (
  cd "$scratch/$1/out/haskell"
  cabal v2-build --offline --builddir="$scratch/$1-dist" > "$scratch/build.log" 2>&1 ||
    { cat "$scratch/build.log" >&2; exit 1; }
  check_tree "$scratch/$1-dist"
)

check_package workdir "K'_Token'" "K'_token"
check_package generated-first "K'_Token" "K'_token'"
check_package source-first "K'_Token'" "K'_token"
check_native workdir
check_native generated-first
printf 'Haskell source and build directories are distinct\n'
