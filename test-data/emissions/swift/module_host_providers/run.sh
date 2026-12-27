#!/bin/sh
# SUBJECT: Swift providers are captured once, stay callable through detached modules and callbacks, and release with the last owner.
set -eu

scratch=$PWD

rm -rf "$scratch/workdir/out"

(
  cd "$scratch/workdir"
  "${KIO_BIN:?}" build "${KIO_TARGET:?}"
)

out="$scratch/workdir/out/swift"
host_build="$scratch/host-build"
mkdir -p "$host_build/.module-cache"
swiftc \
  -Onone \
  -module-name ProviderProbe \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/ProviderProbe.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libProviderProbe.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lProviderProbe \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
if swiftc -typecheck -module-cache-path "$host_build/.module-cache" -I "$host_build" "$scratch/host/negative.swift" > "$scratch/negative.log" 2>&1; then
  echo 'invalid Swift host calls unexpectedly typechecked' >&2
  exit 1
fi
for line in 4 5 6; do
  if ! grep -q "negative.swift:$line:" "$scratch/negative.log"; then
    cat "$scratch/negative.log" >&2
    exit 1
  fi
done
swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lProviderProbe \
  "$scratch/host/failure.swift" \
  -o "$host_build/failure"
if sh -c 'ulimit -c 0; "$1"' sh "$host_build/failure" > "$scratch/failure.log" 2>&1; then
  echo 'failing provider unexpectedly returned' >&2
  exit 1
fi
if ! grep -q '^first provider$' "$scratch/failure.log" ||
   ! grep -q '^failing provider$' "$scratch/failure.log" ||
   grep -q '^unexpected later provider$' "$scratch/failure.log"; then
  cat "$scratch/failure.log" >&2
  exit 1
fi
