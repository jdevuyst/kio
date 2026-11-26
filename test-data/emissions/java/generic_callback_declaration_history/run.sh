#!/bin/sh
# SUBJECT: A checked row and a frozen nominal payload each preserve their callback name when live exports begin using it.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-callback-declarations.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
