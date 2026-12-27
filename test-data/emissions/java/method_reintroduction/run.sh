#!/bin/sh
# SUBJECT: A reintroduced host method starts a new name allocation episode while its provider remains continuous.
set -eu
scratch=$PWD/workdir
cp host/Driver.java host/Before.java host/before.sig.kio "$scratch/"
cd "$scratch"
cp app.sig.kio final.sig
cp before.sig.kio app.sig.kio
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/app/*.java Before.java
java -Djava.io.tmpdir="$scratch" -cp classes Before
cp final.sig app.sig.kio
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/src/main/java/app/*.java Driver.java
java -Djava.io.tmpdir="$scratch" -cp classes Driver
