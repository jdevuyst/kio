#!/bin/sh
# SUBJECT: Maven includes classes from normally excluded directories and keeps library sources out of resources and tests.
# CONTRACT: specs/backends/java.md#output-layout
set -eu
scratch=$PWD
cd "$scratch/workdir"
cp _darcs.pkg.kio "$scratch/default.pkg.kio"

for package in src.main.resources src.test.java src.test.resources _darcs; do
  if [ "$package" = _darcs ]; then
    cp "$scratch/default.pkg.kio" _darcs.pkg.kio
  else
    sed "s|baseline v21;|baseline v21; naming { package \"$package\"; };|" "$scratch/default.pkg.kio" > _darcs.pkg.kio
  fi
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
  mvn -B -ntp -q -f out/java/pom.xml clean package > "$scratch/build.log" || { cat "$scratch/build.log" >&2; exit 1; }
  jar tf out/java/target/_darcs-0.0.0.jar > "$scratch/entries"
  directory=$(printf '%s' "$package" | tr . /)
  if ! grep -Eq "^$directory/Darcs[.]class[[:space:]]*$" "$scratch/entries" || grep -Eq '\.java[[:space:]]*$' "$scratch/entries"; then
    printf 'unexpected library JAR contents for %s\n' "$package" >&2
    cat "$scratch/entries" >&2
    exit 1
  fi
  find out/java/target/classes -type f -name '*.java' > "$scratch/resources"
  if [ -s "$scratch/resources" ]; then
    printf 'library sources copied as resources for %s\n' "$package" >&2
    cat "$scratch/resources" >&2
    exit 1
  fi
  if [ -d out/java/target/test-classes ]; then
    find out/java/target/test-classes -type f > "$scratch/tests"
    if [ -s "$scratch/tests" ]; then
      printf 'library files in Maven test output for %s\n' "$package" >&2
      cat "$scratch/tests" >&2
      exit 1
    fi
  fi
done
printf 'Maven packaged only the library classes\n'
