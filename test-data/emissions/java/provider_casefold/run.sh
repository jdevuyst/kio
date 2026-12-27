#!/bin/sh
# SUBJECT: Provider class names remain distinct under case-insensitive filename comparison while getters retain Java spelling.
set -eu
scratch=$PWD/workdir
cp host/Driver.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
