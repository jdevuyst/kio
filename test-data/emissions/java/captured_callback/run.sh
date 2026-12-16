#!/bin/sh
# SUBJECT: A callback retains its original host when passed between two live instances.
set -eu
scratch=$PWD
(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

mkdir classes
javac -d classes workdir/out/java/probe/*.java host/Driver.java
java -cp classes Driver
