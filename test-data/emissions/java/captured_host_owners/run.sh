#!/bin/sh
# SUBJECT: Java host owners are acquired once and retained by calls and escaped callbacks.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-owners.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
mkdir -p "$scratch/classes"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/owners/*.java
)
javac -J-Djava.io.tmpdir="$scratch" -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch" -cp "$scratch/classes" Driver
