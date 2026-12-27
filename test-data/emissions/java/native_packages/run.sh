#!/bin/sh
# SUBJECT: A Maven client resolves both generated JARs and sees the same parameter names and behavior as a direct classpath client.
# CONTRACT: specs/backends/java.md#output-layout
set -eu
scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
(cd other && "$KIO_BIN" build "$KIO_TARGET")
mvn -B -ntp -q -f "$scratch/host/pom.xml" clean package >"$scratch/build.log" || { cat "$scratch/build.log" >&2; exit 1; }
separator=:
case "$scratch" in
  [A-Za-z]:*) separator=';' ;;
esac
classpath="out/java/target/alpha-0.0.0.jar${separator}other/out/java/.kio-maven/beta-api-0.0.0.jar"
javac --release 21 -cp "$classpath" -d "$scratch/host" "$scratch/host/Main.java"
java -cp "${classpath}${separator}$scratch/host" Main >"$scratch/direct.log"
java -cp "${classpath}${separator}$scratch/host/client/target/classes" Main >"$scratch/client.log"
cmp "$scratch/direct.log" "$scratch/client.log"
cat "$scratch/client.log"
