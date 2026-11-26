#!/bin/sh
# Rewriting a legal near-limit source filename uses a bounded sibling name.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/fmt-long-filename.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
stem=$(printf '%0246d' 0 | tr 0 a)
source="$scratch/$stem.kio"
printf 'mod %s;\npub fn run( ) { ( ) }\n' "$stem" > "$source"
cp "$source" "$scratch/before"
"$KIO_BIN" fmt "$source" >/dev/null
if cmp -s "$source" "$scratch/before"; then
  printf 'formatter did not rewrite the file\n' >&2
  exit 1
fi
"$KIO_BIN" fmt --check "$source" >/dev/null
printf 'long filename formatted\n'
