#!/bin/sh
# SUBJECT: A callback retains its original host when relayed through nested calls between instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

mkdir classes
javac -d classes workdir/out/java/src/main/java/probe/*.java host/Driver.java
java -cp classes Driver
