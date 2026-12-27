#!/bin/sh
# SUBJECT: An old provider override stays source-compatible after its owner retires, without imposing acquisition on live hosts.
set -eu
scratch=$PWD/workdir
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/app/*.java
javac -J-Djava.io.tmpdir="$scratch" -Xlint:deprecation -Werror -cp classes -d classes Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
