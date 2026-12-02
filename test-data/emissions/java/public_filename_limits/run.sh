#!/bin/sh
# SUBJECT: Public Java receiver names remain readable up to the actual native classfile component boundary.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-filename.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cp -R namespace-invalid "$scratch/namespace-invalid"
cp -R max-package "$scratch/max-package"
mkdir -p "$scratch/classes"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/limits/*.java
)
javac -J-Djava.io.tmpdir="$scratch" -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch" -cp "$scratch/classes" Driver
(
  cd "$scratch/max-package"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/billing/*.java "$scratch/host/LongHandle.java"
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
