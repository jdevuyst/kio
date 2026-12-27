#!/bin/sh
# SUBJECT: Java host type parameters retain source names, sealed collision priority, and exact role types.
set -eu
scratch=$PWD
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -parameters -d "$scratch/classes" out/java/src/main/java/probe/*.java
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" Driver
