#!/bin/sh
# SUBJECT: History-only nominal namespace holders are deprecated while live descendants keep shared holders live.
# CONTRACT: specs/backends/java.md, Deprecated host items and Item naming.
set -eu

scratch=$PWD
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -d "$scratch/classes" out/java/src/main/java/retention/*.java
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:all -Werror \
  -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" Driver
