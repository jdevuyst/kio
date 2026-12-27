#!/bin/sh
# SUBJECT: A surviving class keeps its case-folded alternative while a reintroduced class reclaims its source name.
set -eu
scratch=$PWD/workdir
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
