#!/bin/sh
# SUBJECT: Typed host callbacks preserve compound payloads through opaque constructor applications.
# CONTRACT: specs/backends/java.md, Higher-kinded types and FFI surface.
set -eu

scratch=$PWD
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -d "$scratch/classes" out/java/src/main/java/substitution/*.java
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked -Werror \
  -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Substitution.java"
java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" Substitution
