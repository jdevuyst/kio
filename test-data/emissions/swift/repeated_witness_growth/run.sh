#!/bin/sh
# SUBJECT: Repeating a generic call keeps private Swift witness code growth bounded.
# CONTRACT: Measured source growth for repeated, lexically captured function witnesses.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/swift-witness-growth.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cd "$scratch/workdir"

measure() {
  cp "$scratch/base.kio" api.kio
  awk -v calls="$1" 'BEGIN {
    value = "value"
    for (i = 0; i < calls; i++) value = "echo(" value ")"
    print "pub fn repeat[Item](value: Item) -> Item { " value " }"
  }' >>api.kio
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  size=$(wc -c < "out/$KIO_TARGET/pkg.swift")
}

cp api.kio "$scratch/base.kio"
measure 8
small=$size
measure 32
growth=$((size - small))
if [ "$growth" -gt 9600 ]; then
  echo "24 additional generic calls added $growth bytes of Swift package source (budget 9600)" >&2
  exit 1
fi
