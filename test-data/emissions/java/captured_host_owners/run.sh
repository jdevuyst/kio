#!/bin/sh
# SUBJECT: Java host owners are acquired once and retained by calls and escaped callbacks.
set -eu
scratch=$PWD
mkdir -p "$scratch/classes"
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/src/main/java/owners/*.java
)
javac -J-Djava.io.tmpdir="$scratch" -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch" -cp "$scratch/classes" Driver
