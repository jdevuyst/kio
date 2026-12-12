#!/bin/sh
# A valid explicit native name is emitted with one advisory on cold and warm builds.
set -eu
scratch=$(mktemp -d "${TMPDIR:?}/native-name-advisory.XXXXXXXX")
trap 'rm -rf "$scratch"' EXIT
cp -R workdir "$scratch/project"
cd "$scratch/project"

"$KIO_BIN" check --deny-warnings >/dev/null 2>"$scratch/check.stderr"
if grep -q '^warning\[' "$scratch/check.stderr"; then
    cat "$scratch/check.stderr" >&2
    exit 1
fi

for cache_status in miss hit; do
    KIO_DEBUG_ARTIFACT_CACHE=1 "$KIO_BIN" build --package java 2>"$scratch/stderr"
    awk -v expected="$cache_status" '
        $1 == "artifact-cache:" && $3 == "java" && ($2 == "miss" || $2 == "hit") {
            if ($2 == expected) matched++
            else unexpected++
        }
        END {
            if (matched != 3 || unexpected) {
                print "expected three Java artifact cache " expected " records"
                exit 1
            }
        }
    ' "$scratch/stderr" >&2
    awk '
        /^warning\[/ {
            if (index($0, "warning[unimportable-target-name]:") && index($0, "`reserved`") && index($0, "java.acme") &&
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
