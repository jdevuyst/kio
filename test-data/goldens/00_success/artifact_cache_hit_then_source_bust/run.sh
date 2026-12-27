#!/bin/sh
set -eu

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX")

mkdir "$scratch/pkg"
cp -R workdir/. "$scratch/pkg/"
cd "$scratch/pkg" || exit

# Build a single target — the impl's own (`$KIO_TARGET`) — so the cache
# probe stays deterministic. The artifact cache keys output per target;
# the source-class bust this case pins behaves identically for any one
# target, and building only one keeps the probe output a fixed line
# count regardless of how many targets the package declares (parallel
# per-target builds would otherwise interleave non-deterministically).
# The JS row is one routing witness for that shared fingerprint transition;
# it does not claim to exercise every backend emitter's cache restoration.
# The probe normalizes the 64-hex key and the target name so the
# expected output is impl-agnostic.
probe() {
  grep -E '^artifact-cache: (hit|miss) ' "$1" \
    | sed -E 's/[0-9a-f]{64}/<key>/' \
    | sed -E "s/(artifact-cache: (hit|miss)) [A-Za-z0-9_-]+/\\1 <target>/"
}

KIO_DEBUG_ARTIFACT_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>cold.err
KIO_DEBUG_ARTIFACT_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>warm.err

perl -0pi -e 's/print\("hi\\n"\[Str\]\)/print("bye\\n"[Str])/' src/m.kio
KIO_DEBUG_ARTIFACT_CACHE=1 "$KIO_BIN" build "$KIO_TARGET" 2>edit.err

printf 'cold cache log:\n'
probe cold.err
printf 'warm cache log:\n'
probe warm.err
printf 'edit cache log:\n'
probe edit.err
