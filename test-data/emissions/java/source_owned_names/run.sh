#!/bin/sh
# SUBJECT: Source-owned Java selectors and declaration paths are directly usable.
set -eu
scratch=$PWD/workdir
cp host/Host.java "$scratch/Host.java"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/contacts/*.java Host.java
java -Djava.io.tmpdir="$scratch" -cp classes Host
