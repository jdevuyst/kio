#!/bin/sh
# SUBJECT: Parameterized host storage remains callable when both usual helper names are enclosing classes.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-storage-name.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
