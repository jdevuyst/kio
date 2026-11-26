#!/bin/sh
# SUBJECT: A provider classfile fits its native filename bound while its getter retains the source name.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-provider-filename.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
