#!/bin/sh
# SUBJECT: Maven JARs retain callable parameter names and coexist with distinct hosts.
# CONTRACT: specs/backends/java.md#output-layout
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-packages.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd other && "$KIO_BIN" build "$KIO_TARGET")
mvn -B -ntp -q -f out/java/pom.xml package >"$scratch/alpha.log" || { cat "$scratch/alpha.log" >&2; exit 1; }
mvn -B -ntp -q -f other/out/java/pom.xml clean package >"$scratch/beta.log" || { cat "$scratch/beta.log" >&2; exit 1; }
classpath="out/java/target/alpha-0.0.0.jar:other/out/java/.kio-maven/target-0.0.0.jar"
javac --release 21 -cp "$classpath" -d "$scratch/host" "$scratch/host/Main.java"
java -cp "$classpath:$scratch/host" Main
