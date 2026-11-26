#!/bin/sh
# SUBJECT: Roleless and parameterized host types need no unused adapters; role adapters and opaque storage remain usable.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/emissions.java-roleless-adapters.XXXXXX")
trap 'rm -rf "$scratch"' EXIT INT TERM HUP
cp -R workdir/. "$scratch/"
cp host/*.java "$scratch/"
cd "$scratch"
"${KIO_BIN:?}" build "${KIO_TARGET:?}"
mkdir classes
javac -J-Djava.io.tmpdir="$scratch" -d classes out/java/app/*.java Driver.java
for obsolete in ObsoletePlainFrom ObsoletePlainTo ObsoleteBoxFrom ObsoleteBoxTo; do
  if javac -J-Djava.io.tmpdir="$scratch" -cp classes -d classes "$obsolete.java" > "$scratch/obsolete.log" 2>&1; then
    printf '%s override still compiles\n' "$obsolete" >&2
    exit 1
  fi
  if ! grep -q "method does not override or implement a method from a supertype" "$scratch/obsolete.log"; then
    cat "$scratch/obsolete.log" >&2
    exit 1
  fi
done
java -Djava.io.tmpdir="$scratch" -cp classes Driver
