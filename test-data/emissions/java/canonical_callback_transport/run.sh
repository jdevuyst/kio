#!/bin/sh
# SUBJECT: A declaration-owned callback retains exact identity through Java and opaque host generics.
# CONTRACT: specs/backends/java.md, Item naming and first-class polymorphism.
set -eu

scratch=$PWD
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -d "$scratch/classes" out/java/src/main/java/proof/*.java
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" Driver
