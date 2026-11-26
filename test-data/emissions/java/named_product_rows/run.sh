#!/bin/sh
# SUBJECT: Named row operations preserve the exact product under an opaque host constructor.
# CONTRACT: specs/backends/java.md, Host record contract and Structural and nominal types.
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-named-product.XXXXXX")
trap 'rm -rf "$scratch"' 0 HUP INT TERM
cp -R workdir "$scratch/workdir"
cp -R host "$scratch/host"
mkdir -p "$scratch/classes" "$scratch/java-tmp"
cd "$scratch/workdir"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -parameters -Xlint:unchecked \
  -d "$scratch/classes" out/java/row_probe/*.java
javac -J-Djava.io.tmpdir="$scratch/java-tmp" -Xlint:unchecked \
  -cp "$scratch/classes" -d "$scratch/classes" "$scratch/host/Driver.java"
java -Djava.io.tmpdir="$scratch/java-tmp" -cp "$scratch/classes" Driver
if javac -J-Djava.io.tmpdir="$scratch/java-tmp" -XDrawDiagnostics -cp "$scratch/classes" \
  -d "$scratch/classes" "$scratch/host/Negative.java" > "$scratch/negative.log" 2>&1; then
  echo 'invalid named row operations unexpectedly compiled' >&2
  exit 1
fi
for line in 5 9; do
  if ! grep -q "Negative.java:$line:" "$scratch/negative.log"; then
    cat "$scratch/negative.log" >&2
    exit 1
  fi
done
