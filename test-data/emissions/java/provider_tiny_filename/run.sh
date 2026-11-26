#!/bin/sh
# SUBJECT: A provider is nameable when its containing host class leaves one filename byte.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-provider-tiny.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/*/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
