#!/bin/sh
# A valid explicit native name is emitted with one advisory on cold and warm builds.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/native-name-advisory.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
cp -R workdir "$scratch/project"
cd "$scratch/project"

for _pass in cold warm; do
    "$KIO_BIN" build 2>"$scratch/stderr"
    awk '
        /^warning:/ {
            if (index($0, "`reserved`") && index($0, "java.acme") &&
                index($0, "JVM") && index($0, "`package`")) {
                found++
            } else {
                print $0 > "/dev/stderr"
                unexpected++
            }
        }
        END {
            if (found != 1 || unexpected) {
                print "expected exactly one actionable warning for java.acme" > "/dev/stderr"
                exit 1
            }
        }
    ' "$scratch/stderr"
done
