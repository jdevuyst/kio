#!/bin/sh
# SUBJECT: A provider is nameable when its containing host class leaves one filename byte.
set -eu
scratch=$PWD/workdir
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/*/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
