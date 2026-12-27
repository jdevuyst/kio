#!/bin/sh
# SUBJECT: Canonical readable callback interfaces and their helpers fit native classfile filenames.
# CONTRACT: specs/backends/java.md, FFI type mapping and Item naming.
set -eu

scratch=$PWD
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"

"${KIO_CASE_TOOL:?}" inspect java-bounded-callback-interfaces \
  out/java/src/main/java/bounded_names/Shapes.java out/java/src/main/java/bounded_names/BoundedNamesHost.java \
  out/java/src/main/java/bounded_names/BoundedNames.java src/api.kio ShapeHost.java bounded_names

javac -J-Djava.io.tmpdir="$scratch" -d "$scratch/classes" out/java/src/main/java/bounded_names/*.java ShapeHost.java
"${KIO_CASE_TOOL:?}" inspect java-classfile-budget "$scratch/classes"
printf 'bounded public names compile\n'
