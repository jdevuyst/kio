#!/bin/sh
# SUBJECT: Provider class names remain distinct under case-insensitive filename comparison while getters retain Java spelling.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-provider-casefold.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
