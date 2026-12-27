#!/bin/sh
# SUBJECT: Public Java receiver names remain readable up to the actual native classfile component boundary.
set -eu
scratch=$PWD
mkdir -p "$scratch/classes"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/src/main/java/limits/*.java
)
javac -J-Djava.io.tmpdir="$scratch" -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch" -cp "$scratch/classes" Driver
(
  cd "$scratch/max-package"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/src/main/java/billing/*.java "$scratch/host/LongHandle.java"
  java -Djava.io.tmpdir="$scratch" -cp "$scratch/classes" LongHandle
)
if (
  cd "$scratch/namespace-invalid"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
) >"$scratch/namespace.log" 2>&1; then
  printf 'oversized Maven artifact filename was accepted\n' >&2
  exit 1
fi
if ! grep -qi jar "$scratch/namespace.log" || ! grep -qi limit "$scratch/namespace.log"; then
  cat "$scratch/namespace.log" >&2
  exit 1
fi
