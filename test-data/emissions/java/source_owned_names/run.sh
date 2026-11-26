#!/bin/sh
# SUBJECT: Source-owned Java selectors and declaration paths are directly usable.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-source-owned.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Host.java "$scratch/Host.java"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/contacts/*.java Host.java
java -Djava.io.tmpdir="$scratch" -cp classes Host
