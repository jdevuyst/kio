#!/bin/sh
# SUBJECT: Java source grouping distinguishes native import/export function types and preserves callback stages.
# CONTRACT: specs/backends/java.md, FFI surface.
set -eu

scratch=$PWD
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" test >&2
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
TMPDIR="$scratch/java-tmp" \
  javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:all -Werror \
    -d "$scratch/classes" out/java/src/main/java/grouped/*.java "$scratch/host/SourceGroups.java"
TMPDIR="$scratch/java-tmp" \
  javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked -XDrawDiagnostics \
    -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/UnsafeCast.java" \
    >"$scratch/unsafe.log" 2>&1 || { cat "$scratch/unsafe.log" >&2; exit 1; }
if ! grep -q 'UnsafeCast.java:.*compiler.misc.unchecked.cast.to.type' "$scratch/unsafe.log"; then
  echo 'expected the unchecked cast in the caller to produce a warning' >&2
  cat "$scratch/unsafe.log" >&2
  exit 1
fi
TMPDIR="$scratch/java-tmp" \
  java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" SourceGroups
