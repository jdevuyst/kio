#!/bin/sh
# SUBJECT: A compatible retired host closure has the correct effect on a colliding live owner.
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
  -warnings-as-errors \
  -module-name History \
  -module-cache-path "$host_build/.module-cache" \
  -emit-module \
  -emit-module-path "$host_build/History.swiftmodule" \
  -emit-library \
  -static \
  -o "$host_build/libHistory.a" \
  "$out"/API.swift "$out"/HostRequirements.swift "$out"/Values.swift "$out"/Implementation.swift "$out"/KioRuntime.swift
swiftc -warnings-as-errors -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" -L "$host_build" -lHistory "$scratch/host/current.swift" \
  -o "$host_build/current"
"$host_build/current"

if swiftc -typecheck -D MISSING_PING -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" "$scratch/host/current.swift" >"$host_build/missing.log" 2>&1; then
  echo 'the current host unexpectedly compiled without ping()' >&2
  exit 1
fi
grep -Fq "requires function 'ping()'" "$host_build/missing.log" || {
  cat "$host_build/missing.log" >&2
  exit 1
}

swiftc \
  -Onone \
  -module-cache-path "$host_build/.module-cache" \
  -I "$host_build" \
  -L "$host_build" \
  -lHistory \
  "$scratch/host/driver.swift" \
  -o "$host_build/driver"
"$host_build/driver"
