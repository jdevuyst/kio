#!/bin/sh
# SUBJECT: Distinct Java facade identities produce distinct classfile paths under case-insensitive filesystem comparison.
# CONTRACT: specs/backends/README.md, Source-derived public names; specs/backends/java.md, Item naming.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir "$scratch/java-tmp"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -d "$scratch/classes" out/java/src/main/java/portable_names/*.java

"${KIO_CASE_TOOL:?}" inspect java-classfile-identities "$scratch/classes"
printf 'Java classfile identities remain distinct under case folding\n'
