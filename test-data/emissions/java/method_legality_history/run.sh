#!/bin/sh
# SUBJECT: A method made illegal by a changed signature moves without displacing an earlier legal sibling.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-method-history.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
