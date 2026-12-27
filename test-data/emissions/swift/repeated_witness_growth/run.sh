#!/bin/sh
# SUBJECT: Repeating a generic call keeps private Swift witness code growth bounded.
# CONTRACT: Measured source growth for repeated, lexically captured function witnesses.
set -eu

scratch=$PWD
cd "$scratch/workdir"

measure() {
  cp "$scratch/base.kio" src/api.kio
  awk -v calls="$1" 'BEGIN {
    value = "value"
    for (i = 0; i < calls; i++) value = "echo(" value ")"
    print "pub fn repeat[Item](value: Item) -> Item { " value " }"
  }' >>src/api.kio
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  api=$(wc -c < "out/$KIO_TARGET/Sources/WitnessGrowth/API.swift")
  implementation=$(wc -c < "out/$KIO_TARGET/Sources/WitnessGrowth/Implementation.swift")
  size=$((api + implementation))
}

cp src/api.kio "$scratch/base.kio"
measure 8
small=$size
measure 32
growth=$((size - small))
if [ "$growth" -gt 9600 ]; then
  echo "24 additional generic calls added $growth bytes of Swift package source (budget 9600)" >&2
  exit 1
fi
