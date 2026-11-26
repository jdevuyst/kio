#!/bin/sh
# SUBJECT: An old callback and a live row alias keep distinct types in one source module.
# CONTRACT: specs/backends/java.md, Item naming and Deprecated host items.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-retained-nominal-row.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -d "$scratch/classes" out/java/archive/*.java
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" Driver
